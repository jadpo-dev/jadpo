---
title: External services
area: 11
status: decided
checked-with: this checkout's jadpo on every gate run
---

# External services
<!-- topic: external-services -->

[Call an outside API](../guides/06-call-an-outside-api.md) does the whole job,
start to finish.

An external service is another company's API, such as Stripe or a courier, or
another Jadpo app. Your actions call it as a function:
`couriers.bookings.create(request)`. Jadpo makes the HTTP request, adds the
secret, picks the host, retries and reads the response. Your code never builds
a URL or sets a header.

### What a typical app needs

This is what a shop needs from outside its own code, and what you write for each:

| It needs | You write |
|---|---|
| A database | One connection in `app.jadpo`, to PostgreSQL |
| To send email | A connection to a mail server or a mail service such as Resend, and a type for each email |
| To keep uploaded files | A connection to one server's disk, or to an S3-compatible service, and a `File` field |
| To call a company's API, such as a courier's | A *provider package*, which describes that API; a connection to it; a call in an action |
| To hear back from that company | A webhook secret on that connection, and a subscriber |
| To share pure helpers between apps, such as a postcode parser | A *library package*, which needs no connection |
| Feature flags, an audit trail, search | Nothing from outside: they are [built in](16-built-in-services.md), and keep their data in your database |

None of this needs Docker or Podman. You need one only if a provider's API is
itself a container that Jadpo runs beside your app, such as Gotenberg ([Running
a service in a container](#running-a-service-in-a-container)).

A **provider package** describes one API in Jadpo: its operations, types,
failures and webhook events. It also says which calls change something and are
safe to repeat, how values are written, and how errors, pages of results and
webhooks work. You write a package once, or install one, and your app connects
to it in `app.jadpo`.

### Where to find each topic

| You want to | Read |
|---|---|
| See one API called, start to finish | [How the pieces fit](#how-packages-connections-capabilities-and-services-fit-together) |
| Install a package, or make one from an OpenAPI document or a docs page | [Where packages come from](#where-packages-come-from), [Where packages live](#where-packages-live) |
| Write a package | [Kinds of package](#kinds-of-package), [The package format](#the-package-format), [What package code may do](#what-package-code-may-do) |
| See what a package offers, and publish one | [A package's surface](#a-packages-surface), [Developing and publishing](#developing-and-publishing-a-package) |
| Connect to a provider and call it | [Connecting in `app.jadpo`](#connecting-in-appjadpo), [Calling](#calling), [A provider's failures](#a-providers-failures) |
| Read an answer whose dates, amounts or names are written oddly | [Decoding](#decoding), [Quantities and money sent as bare numbers](#quantities-and-money-sent-as-bare-numbers) |
| Make several calls in order, safely | [Several changing calls through a package](#several-changing-calls-through-a-package) |
| Receive webhooks and queue messages | [Receiving from outside](#receiving-from-outside) |
| Call an API as one of your users | [OAuth grants](#oauth-grants) ▲ partly built |
| Call another Jadpo app | [Packages from other Jadpo apps](#packages-from-other-jadpo-apps) |
| Choose who sends email or stores files | [Capabilities](#capabilities) |
| Work without calling the provider | [Provider calls in development](#provider-calls-in-development), [Tests and fakes](#tests-and-fakes) |
| Talk to devices | [WebSocket](#the-websocket-driver), [MQTT](#the-mqtt-driver), [Matter](#matter-devices) ▲ partly built |

## How packages, connections, capabilities and services fit together
<!-- topic: how-integrations-fit-together -->

Here is an app that books a collection with a courier, with nothing left out.
Acme Couriers publishes no package, so the app describes its API itself, in
`shared/providers/`. If a package exists, `jadpo package add` brings those
files, and you write only the connection, the settings and the action.

### The connection and its settings

The connection goes in `app.jadpo`:

`app.jadpo`:

```jadpo check project=pieces-fit file=app.jadpo
application {
    connections: {
        couriers: {
            package: AcmeCouriers.v1
            domains: [shipping]
            credential: config.couriers_api_key
            environment: config.couriers_environment
        }
    }
}
```

| Line | What it does |
|---|---|
| `couriers: {` | Your name for the connection |
| `package: AcmeCouriers.v1` | The package that describes the API, below |
| `domains: [shipping]` | The domains whose actions may call it |
| `credential: config.couriers_api_key` | The secret, read from a setting |
| `environment: config.couriers_environment` | Which of the courier's hosts to use, `.sandbox` or `.live` |

The two values are settings:

`config.jadpo`:

```jadpo check project=pieces-fit file=config.jadpo
config {
    couriers_api_key: Text {
        secret: true
    }
    couriers_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
```

### The package

The package starts with its name:

`shared/providers/acme_couriers/v1/package.jadpo`:

```jadpo check project=pieces-fit file=shared/providers/acme_couriers/v1/package.jadpo
/// Acme Couriers' booking API, written from its documentation.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

Both keys are required. `Licence.proprietary` suits a package that only your
app uses. `jadpo:` is the lowest Jadpo version the package says it needs. Jadpo
doesn't compare it with anything yet, so `"1.0"` passes on every release.

Then it says how the API is reached: with JSON over HTTP, at one of two hosts,
with the secret as a bearer token.

`shared/providers/acme_couriers/v1/provider.jadpo`:

```jadpo check project=pieces-fit file=shared/providers/acme_couriers/v1/provider.jadpo
/// Acme Couriers' booking API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    credential: CredentialScheme.bearer
}
```

A **resource** is a group of the API's operations. This one has one operation:

`shared/providers/acme_couriers/v1/resources/bookings.jadpo`:

```jadpo check project=pieces-fit file=shared/providers/acme_couriers/v1/resources/bookings.jadpo
public resource bookings {
    create: {
        method: HttpMethod.post
        path: "/v1/bookings"
        input: CreateBooking
        output: Booking
        changes: true
        idempotent: true
        source: PackageSource.written
    }
}
```

| Line | What it does |
|---|---|
| `create: {` | The operation's name |
| `input: CreateBooking` | What the call sends, a type below |
| `output: Booking` | What the courier answers with, a type below |
| `changes: true` | The call changes something at the courier |
| `idempotent: true` | It is safe to send again, here because repeating it books one collection. So Jadpo may retry it |
| `source: PackageSource.written` | A person wrote this from the courier's documentation, and didn't import it ([Provenance and confirmation](#provenance-and-confirmation)) |

The two types say what goes out and what comes back:

`shared/providers/acme_couriers/v1/types/create_booking.jadpo`:

```jadpo check project=pieces-fit file=shared/providers/acme_couriers/v1/types/create_booking.jadpo
/// What booking a collection takes.
public type CreateBooking = Object {
    postcode: Text {
        personal: PersonalData.contact
    }
}
```

`shared/providers/acme_couriers/v1/types/booking.jadpo`:

```jadpo check project=pieces-fit file=shared/providers/acme_couriers/v1/types/booking.jadpo
/// A booked collection.
public type Booking = Object {
    id: Text
}
```

### The call

Now an action can call it:

`domains/shipping/actions/book.jadpo`:

```jadpo check project=pieces-fit file=domains/shipping/actions/book.jadpo
use app { couriers }
use shared/providers/acme_couriers

/// Books a collection with the courier, through its connection.
action book(request: AcmeCouriers.CreateBooking) -> AcmeCouriers.Booking {
    return couriers.bookings.create(request)
}
```

| Line | What it does |
|---|---|
| `use app { couriers }` | Brings in the connection |
| `use shared/providers/acme_couriers` | Brings in the package. Its public names are written `AcmeCouriers.<name>` |
| `return couriers.bookings.create(request)` | Makes the call: connection, resource, operation |

Run `jadpo records update` once, to write down the hosts the app can reach.
Then check the project:

```sh run project=pieces-fit
jadpo check
```

```text output
To review
  Go through each type against the provider's documentation, then add it to
  `reviewed:` in its package's `provider.jadpo` (agent)
    AcmeCouriers.v1  Booking, CreateBooking; 0 of 2 reviewed

Not yet confirmed
  Record each with `jadpo package record`, which checks a sandbox answer
  against its types (agent)
    couriers.bookings.create

checked: 2 to review, 1 unconfirmed, 8 files
```

The check passes, and lists two things still to do:

- **To review.** Your agent goes through each type the call reaches against the
  courier's documentation, then lists it in `reviewed:` in `provider.jadpo`. To
  publish a package, every public type must be listed.
- **Not yet confirmed.** No real answer from the courier has been checked
  against the types you wrote. `jadpo approval` shows a person what ships
  unconfirmed.

To confirm the call, put a sandbox key in `.env.local` and run `jadpo package
record couriers bookings.create --input '{"postcode": "M1 1AA"}'`. It calls the
sandbox once, checks the answer and keeps it in the package as a recording
([Provenance and confirmation](#provenance-and-confirmation)).

### A database and email

A database and mail are connections too. They use a **driver** built into
Jadpo, so there is no package to write:

`app.jadpo`:

```jadpo check project=pieces-fit-drivers file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        mail: {
            driver: Driver.smtp
            host: config.smtp_host
            credential: {
                username: config.smtp_username
                password: config.smtp_password
            }
        }
    }
    email: {
        connection: mail
        from: config.mail_sender
    }
}
```

`config.jadpo`:

```jadpo check project=pieces-fit-drivers file=config.jadpo
config {
    database_url: PostgresUrl
    mail_sender: Email
    smtp_host: Hostname
    smtp_password: Text {
        secret: true
    }
    smtp_username: Text
}
```

`email:` names the connection that sends the app's email, whichever provider it
is. That makes email a **capability**: a job whose provider you choose in
`app.jadpo`.

### What each one is

| Term | What it is | Declared in | Runs |
|---|---|---|---|
| **Package** | Jadpo source shared between apps. A *library package* holds types, failures and pure functions (`Postcodes.uk.parse`). A *provider package* describes one outside API ([Kinds of package](#kinds-of-package), [The package format](#the-package-format)) | `packages/<name>/<version>/` when installed; the app's own in `shared/providers/` | Compiled into the app. It is never a process, a container or native code of its own |
| **Provider** | The outside API a provider package describes: Stripe, a courier, another Jadpo app | Nowhere in the app: it is the other end of the call | Wherever its owner runs it: on the internet (`hosts:`), or at an address a setting gives (`host:` on the connection) |
| **Connection** | One entry in `connections:`: a driver (`driver: Driver.x`) or a provider package (`package: X.vN`), with its settings, its credential and the domains that may call it. It is one resource: a database, a store of files, one account at a provider ([Connecting in `app.jadpo`](#connecting-in-appjadpo)) | `app.jadpo`, its values read from `config.jadpo` settings | Opened by the runtime, inside the app |
| **Driver** | Native code in Jadpo that speaks one protocol: PostgreSQL, SMTP, the disk, Cloudflare Queues, Kafka, OpenAI-compatible model servers, OpenID Connect, GitHub's sign-in, S3, Redis. Drivers come only with a Jadpo release, never in a package ([No presets, no dependencies](#no-presets-no-dependencies)) | `driver:` on a connection | Inside the app, talking to a server the operator runs |
| **Capability** | A job Jadpo itself does, with one API in your code whatever fills it: `database`, `email`, `files`, `ai` and the rest. One connection fills it: a driver, or a provider package with a `provides/<capability>.jadpo` ([Capabilities](#capabilities)) | `app.jadpo`: `email: { connection: mail }`, `store: sheets` on a `File` field | Wherever the connection that fills it runs |
| **Built-in service** | A backend feature Jadpo provides: feature flags, rate limits, files, email, audit, search ([Built-in services](16-built-in-services.md)). Email, files and search do their outside work through a capability. Flags, rate limits and audit keep their data in the app's own stores | Where [Built-in services](16-built-in-services.md) says: `flags.jadpo`, `rate_limit:`, `type X = EmailMessage`, `File` fields | Inside the app. It isn't a process or a container |

There is a seventh, a *service run by Jadpo*: a container Jadpo starts beside
the app for a provider package ([Running a service in a
container](#running-a-service-in-a-container)).

### Two words that mean two things

**`runs:`** means different things in two places:

| Written on | It says | Looks like | Built |
|---|---|---|---|
| A deployable, in `app.jadpo` | Which background work that deployable runs ([`runs:`](14-tooling.md#runs-the-background-work-it-runs)) | `runs: [Trigger.schedules]` | Yes |
| A provider, in a package's `provider.jadpo` | The container Jadpo starts for that provider ([Running a service in a container](#running-a-service-in-a-container)) | `runs: { image: "…" port: 3000 }` | Yes, in `jadpo dev` and a native deployable |

**"Service"** has two meanings too. A *built-in service*, such as feature
flags, runs inside your app. A *service run by Jadpo* is a container beside it.

### How they relate

```text
the app's process: jadpo dev's interpreter, or a native or Workers deployable
│
├── domain code ── calls ──► library package             pure functions, in process
│
├── domain code ── calls ──► connection: provider package ── HTTPS ──► provider's API
│                                                    on the internet (hosts:), or at host:
│
└── built-in services: flags, rate limits, email, files, search, ...
       │ outside work goes through a capability
       └──► capability: email, files, database, ai, ...
              filled by one connection, either
              ├── a built-in driver ──────────── its protocol ──► a server the operator runs:
              │                                                  PostgreSQL, SMTP
              └── a provider package's provides/ ── HTTPS ──────► provider's API:
                                                                 Resend
```

- **Calling a provider** always goes through a connection, from an action in a
  domain the connection lists ([Calling](#calling)).
- **Your code never names what fills a capability.** It has an `EmailMessage`
  type or a `File` field, and `app.jadpo` picks the connection. So to change
  provider, you change `app.jadpo` and its settings, not your domains.
- **One package can do both.** Resend's fills `email`, and the domains its
  connection lists can also call its own operation, `emails.send`.
- **Packages fill capabilities but never invent them.** They can't bring a
  driver or depend on another package.
- **You run anything that keeps data.** Jadpo reaches PostgreSQL and an SMTP
  server at the address a setting gives, and never runs them.

### Where each runs

| | `jadpo dev` | `jadpo test` | Native deployable | Workers deployable |
|---|---|---|---|---|
| Library package | In process | In process | Compiled in | Compiled in |
| Provider package's calls | Faked by default, from its recordings or generated answers; operations named in `development: { sandbox: }` go to the sandbox, never live ([Provider calls in development](#provider-calls-in-development)) | Always faked; a test scripts answers with `fakes:` ([Tests and fakes](#tests-and-fakes)) | HTTPS to the live or sandbox host the connection's `environment:` picks, or to its `host:` | The same, through the Worker's `fetch` |
| Database, `Driver.postgres` | The address its setting gives, else a disposable PostgreSQL started from the machine's PostgreSQL tools | A copy per test on a disposable PostgreSQL, or on `JADPO_TEST_DATABASE_URL`'s server | The operator's PostgreSQL | The operator's PostgreSQL, through Hyperdrive |
| Email, by SMTP or a mail package | Caught in the dev inbox | Caught in `email.sent` | The SMTP server, or the mail package's API | The same; SMTP on port 587 only |
| Files | The disk driver, in `.jadpo/files/` | An in-memory store | The disk driver, on one server | The S3 driver; Workers has no disk |

`jadpo check` refuses a deployable whose target can't run a connection it
reaches, and names what to use instead. On Workers that is the disk, and SMTP
on port 25 ([Targets](#targets)).

**You don't need Docker or Podman** to check, test, run or build an app. The
disposable PostgreSQL comes from the machine's own PostgreSQL tools, a native
deployable is one binary ([A native
deployable](14-tooling.md#a-native-deployable)), and a Workers deployable is a
Worker.

### What is built of these

These parts of this page aren't built yet: the `scanning` capability, importers
other than `openapi`, choosing a provider when deploying, and walking a
provider's list through an OAuth grant. The full record is this page's [What is
built](#what-is-built) and [Built-in
services'](16-built-in-services.md#what-is-built).

## Running a service in a container
<!-- topic: running-a-service-in-a-container -->

Some providers' APIs are container images you run yourself, such as Gotenberg,
which turns HTML into PDFs. Jadpo can run one beside your app, through Docker
or Podman, in `jadpo dev` and in a native deployable. This is called a *service
run by Jadpo*.

The package names the image with `runs:`, and the connection says which outside
hosts the container may reach. (A deployable has a different `runs:`, which
[lists its background work](14-tooling.md#runs-the-background-work-it-runs).)

```jadpo check project=p-k11-service file=shared/providers/acme_pdf/v1/provider.jadpo
/// Acme's PDF service, run beside the app.
provider {
    protocol: Protocol.json_http
    runs: {
        image: "acme/pdf:1@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b"
        port: 3000
        asks: ["fonts.example.com"]
    }
}
```

```jadpo check project=p-k11-service file=app.jadpo
application {
    connections: {
        pdfs: {
            package: AcmePdf.v1
            domains: [printing]
            outbound: ["fonts.example.com"]
        }
    }
}
```

```jadpo check project=p-k11-service file=shared/providers/acme_pdf/v1/package.jadpo
/// Acme's PDF service.
package AcmePdf.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p-k11-service file=domains/printing/types/line.jadpo
/// A line of text.
type Line = Text {
    max_length: 200
}
```

```jadpo check project=p-k11-service file=domains/printing/actions/echo.jadpo
use printing/types { Line }

/// Gives a line back.
action echo(line: Line) -> Line {
    return line
}
```

| Line | What it does |
|---|---|
| `image: "acme/pdf:1@sha256:4a2b7c1e9d0f3a5b6c8d7e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d5e4f3a2b"` | The image, pinned by its digest, so it is always the same one |
| `port: 3000` | The port the service listens on inside the container |
| `asks: ["fonts.example.com"]` | The outside hosts the service needs |
| `outbound: ["fonts.example.com"]` | The hosts this app lets it reach |

You give no address: `jadpo dev` starts the image and hands the connection one,
and `jadpo test` answers calls with the package's fake.

### Printing PDFs with Gotenberg

Here is Gotenberg's package and a connection to it, which fills the `documents`
capability ([PDFs](16-built-in-services.md#pdfs)):

```jadpo fragment
// packages/gotenberg/v9/provider.jadpo
/// Gotenberg's HTTP API, run by Jadpo as a container beside the app.
provider {
    protocol: Protocol.multipart_http
    runs: {
        image: "gotenberg/gotenberg:9.12.0-chromium@sha256:ba65b2fee2749b6e55e3bdb60d4ea5f55f970a0182cd06dd37e54527f0550a49"
        port: 3000
    }
    max_concurrent: 6
    settings: {
        paper: Text
    }
}

// packages/gotenberg/v9/provides/documents.jadpo
/// Prints each document's HTML with Chromium; the answer is the PDF.
provide documents {
    pdf: {
        call: chromium.convert_html
        input: {
            index_html: document.html
            paper_size: settings.paper
            print_background: true
        }
        pdf: response
    }
}

// app.jadpo
application {
    connections: {
        pdfs: {
            package: Gotenberg.v9
            paper: "A4"
            timeout: 30s
        }
    }
    documents: {
        connection: pdfs
    }
}
```

`index_html` is a `Bytes` field spelt `index.html` when it is sent, so
Gotenberg gets the HTML as the file it looks for. Gotenberg answers with the
PDF itself, and `pdf: response` reads the whole answer ([An answer read
whole](#an-answer-read-whole)).

| Where | What happens |
|---|---|
| `jadpo dev` | It starts the container |
| `jadpo test` | Nothing starts: the package's fake answers |
| Native deployable | It starts and looks after the container itself. `jadpo build` also writes a Compose file for it |
| Workers deployable | Workers runs no containers, so you host the service elsewhere and give the connection its address, `host:` |

### Services

- **A service keeps no data.** It has no volume, and each copy of your app runs
  its own. Anything that holds data, such as PostgreSQL or Redis, you run
  yourself, and the app reaches it through a driver.
- **It never starts until a person approves the image.** Installing the package
  shows the image, its digest and the hosts it asks for. A new or changed image
  needs an acceptance, so an upgrade can't swap in another image unseen. That
  holds for your app's own integrations in `shared/providers/` too.
- **It reaches no outside host unless you grant it.** A package only asks
  (`asks:`), and the connection grants (`outbound: [...]`). A new grant needs a
  person's acceptance (`NetworkChange.host_added`). Until then `jadpo check`
  names the hosts and the line that grants them ([How a service reaches the
  hosts it is granted](#how-a-service-reaches-the-hosts-it-is-granted)).
- **It is always locked down.** It has no outside network unless granted, is
  never privileged, has no access to the machine's disk, and can't send raw
  packets, so it can't pose as another service and use that one's grants.
- **You never write an address, a Dockerfile or a Compose file.** Each app has
  a private network for itself and its services, and Jadpo gives each
  connection its service's address. Two packages can both use port 3000.
- **You need Docker or Podman only if you have a service.** When one is needed
  and none is found, `jadpo dev` and the deployable say how to install one.

#### Managing services

[`jadpo services`](14-tooling.md#jadpo-services) lists each service with its
image, state, health, CPU and memory, restarts and uptime. `jadpo services
start`, `stop` and `restart <name>`, `logs <name>` (`--follow`, `--since`) and
`shell <name>` (development only) manage them. Each takes `--json`.

They ask the running `jadpo dev`, or with `--deployable` a deployable. What a
service prints joins the app's OpenTelemetry logs under its name, and a call to
it appears in a request's trace as a provider call.

### How `jadpo dev` runs a service

`jadpo dev` uses the engine `DOCKER_HOST` names, or else the first that answers
of Docker, Docker Desktop, Podman, Colima and OrbStack.

For each connection to a package with `runs:`:

1. It makes the app's network, `jadpo-<folder>-<8 hex digits of the project's
   path>`.
2. It pulls the image by its digest, if the engine doesn't have it.
3. It starts the container afresh as `<network>-<connection>`, its port
   published on `127.0.0.1` at a port the engine picks.
4. It gives the connection that address. Calls go there over plain HTTP, and
   the call log gives their source as `service`.

The ready screen's `services` row gives each service's address, or why it isn't
running. With `--json` it is a `services` list of each one's `connection`,
`image`, `state` (`running`, `waiting`, `no_engine`, `faked` or `failed`),
`address` and `alert`.

**How it is locked down.** The network has no address translation, so nothing
beyond the machine answers the service. The container isn't privileged and
can't gain privileges, has nothing of the machine's disk mounted, and has no
`NET_RAW`.

**When it starts.** The image must be accepted: either the default branch's
network record already runs it, or an acceptance lists it as `<connection>:
PackageChange.service_image`. In a folder that isn't a git repository, or a
project new since its base, there is nothing to compare with, so it starts.

**When it can't start,** because the image isn't accepted or there is no
engine, its calls answer as a provider that is down, and an alert says what to
do. `--fake <connection>` keeps a service faked and starts nothing.

**While it runs,** each save keeps the services in step with your code, and one
that stops by itself is started again. Stopping `jadpo dev` removes the
containers and the network.

### How a native deployable runs its services

The deployable starts its services itself, after checking its stores and before
it listens. It finds the engine as `jadpo dev` does.

- **Restarts.** It checks each service every second. One that stopped, or
  failed its health check, is started again after a second. The wait doubles up
  to a minute while it keeps stopping, and goes back to a second once it has
  run for a minute.
- **A service that can't start** doesn't stop the deployable. Its calls answer
  as a provider that is down while the deployable keeps trying.
- **Stopping.** Once it has stopped serving, it removes the containers it
  started and the network.

**The Compose file.** `jadpo build` also writes `compose.yaml` beside the
binary, with each service as the deployable would start it. Use it if you
prefer to start them yourself: a container already running the right image
under its name is used as it is, and left running afterwards. Any other is
replaced. The network is `jadpo-<app>-<deployable>` and a container
`jadpo-<app>-<deployable>-<connection>`, so two apps on one server never share
a network. The names are made as a Worker's are ([A Workers
deployable](14-tooling.md#a-workers-deployable)), and the build screen's
`services` and `compose` lines show them ([A native
deployable](14-tooling.md#a-native-deployable)).

**What it logs.** These go with the app's OpenTelemetry logs when `telemetry:`
sends them ([What it logs](14-tooling.md#what-it-logs)):

| Event | With |
|---|---|
| `service.started`, `service.failed`, `service.stopped` | |
| `service.restarted` | `restarts`, `exit_code` and `why`: `exited`, `unhealthy`, `removed` or `asked` |
| `service.output`, a line the service wrote | `service`, `stream` and `line` |
| `gateway.started` | `address`, `hosts` and `adopted` |
| `gateway.failed` | `message` |

`jadpo services --deployable <name>` asks the running deployable through a Unix
socket that only the app's user can reach. It is in the folder
`JADPO_SERVICES_SOCKETS` names, or else `jadpo-services` in the system's
temporary folder ([`jadpo services`](14-tooling.md#jadpo-services)).

### Services on Workers

Workers runs no containers. `jadpo check` refuses a Workers deployable that
calls a service until its connection gives `host:`, a `Url` setting with the
address where you host it
([`deployable.target_unsupported`](../errors/deployable.target_unsupported.md)).

The Worker then calls it over HTTPS as it calls any API, and Jadpo runs nothing
for it. For erasing personal data, it counts as any other provider. A native
deployable's connection can take `host:` too, for a service run elsewhere.

### How a service reaches the hosts it is granted

A service can reach the hosts in its connection's `outbound:`, by name, on
ports 80 and 443, and nothing else. It needs no proxy setting: it connects as
it would anywhere.

Its traffic goes through the app's **egress gateway**, two small containers
Jadpo starts beside the services:

- **The first is on the services' network.** It answers DNS for the granted
  names only, and says any other doesn't exist. It passes a connection on only
  when that service is granted the host it names. A request with no name, for
  another port, or with an address in place of a name is closed. TLS stays
  between the service and the host.
- **The second is the only container with a way out.** It connects only to the
  host's public addresses, never to the machine, its network or a cloud's
  metadata address. So nobody can point a granted name back inside.

Both have no shell, a read-only disk and no privileges, and print what they refused.

`jadpo dev` and a native deployable start the gateway before the first service
that has a grant, as `<network>--gateway` and `<network>--way-out`, with a
network `<network>--egress` between them. They start it again when it stops or
the grants change, and remove it with the services. If it can't start, the
services still run but reach none of their hosts, and `jadpo dev`'s alert or
the `gateway.failed` event says why.

The image is `ghcr.io/jadpo-dev/gateway`, at the release's version.
`JADPO_GATEWAY_IMAGE` names another, such as a mirror. The Compose file runs
the gateway too, but it can't set a service's DNS. So there a service still
finds its granted names, and others aren't refused but lead nowhere.

## Kinds of package
<!-- topic: kinds-of-package -->

A package is Jadpo code shared between apps. There are two kinds, in the same
format:

| Kind | Contains | Used as |
|---|---|---|
| Library | Types, failures and pure functions, by `shared/`'s rules: no entities, no routes, no network | `Postcodes.uk.parse(text)`, `Postcodes.UkPostcode` |
| Provider | One API at one version: its operations, types, failures, events and how it is reached. It may also have package actions, subscribers, capability mappings and library functions | A connection: `stripe.payment_intents.create(...)` |

Here is a whole library package and an action that uses it. It is the app's
own, so it is in `shared/providers/`:

```jadpo check project=kinds-library file=app.jadpo hidden
application {}
```

`shared/providers/postcodes/v2/package.jadpo`:

```jadpo check project=kinds-library file=shared/providers/postcodes/v2/package.jadpo
/// UK postcodes: tidying them as people write them.
package Postcodes.v2 {
    licence: Licence.mit
    jadpo: "1.0"
}
```

`shared/providers/postcodes/v2/types/postcode.jadpo`:

```jadpo check project=kinds-library file=shared/providers/postcodes/v2/types/postcode.jadpo
/// A UK postcode.
public type Postcode = Text {}
```

`shared/providers/postcodes/v2/libraries/uk.jadpo`:

```jadpo check project=kinds-library file=shared/providers/postcodes/v2/libraries/uk.jadpo
/// Tidying UK postcodes.
public library uk {
    /// A postcode in capitals, with the spaces around it left out.
    function tidy(postcode: Postcode) -> Postcode {
        return Postcode(text.upper(text.trim(postcode)))
    }
}
```

`domains/addresses/actions/tidy_postcode.jadpo`:

```jadpo check project=kinds-library file=domains/addresses/actions/tidy_postcode.jadpo
use shared/providers/postcodes

/// Tidies a customer's postcode.
action tidy_postcode(postcode: Postcodes.Postcode) -> Postcodes.Postcode {
    return Postcodes.uk.tidy(postcode)
}
```

| Line | What it does |
|---|---|
| `package Postcodes.v2 {` | The package's name and version |
| `public type Postcode = Text {}` | `public` lets the app use it |
| `public library uk {` | A named group of pure functions |
| `return Postcode(text.upper(text.trim(postcode)))` | Takes off the spaces around it and puts it in capitals |
| `use shared/providers/postcodes` | Brings the package in. A library package needs no connection |
| `return Postcodes.uk.tidy(postcode)` | Calls it: package, library, function |

You call a provider package through a connection instead. [How the pieces
fit](#how-packages-connections-capabilities-and-services-fit-together) has a
whole one.

### Which kind a package is

You don't declare the kind. A package with a `resources/` folder is a provider
package, and you need a connection to call its operations. One without is a
library package. You can call a provider package's library functions without a
connection.

### What can be stored

**From a library package,** you can store types in entity fields and use them
in a route's input and output. When an upgrade changes a stored type, the
change shows in the upgrade plan and the migration, as a change to your own
type does.

**From a provider package,** store only IDs and plain values. None of its
object or enum types may be part of a route's `Input` or `Output`, its library
types included. The next version of the API is a new package, so your data and
your API must not depend on this one. Keep what you need as built-in types
(money, countries, phone numbers) or as your own.

### What isn't a package

- **A feature isn't a package.** You don't install invitations or billing. Your
  coding agent writes them, and the compiler catches the dangerous mistakes.
  Much of what other frameworks take from packages, such as sign-in, flags,
  audit, files and email, is built into Jadpo.
- **A driver isn't a package.** Anything that needs native code, such as a new
  database or signing scheme, comes only in a Jadpo release. Packages never
  carry native or WebAssembly code.

### Built in, or a library package

A type or function is built into Jadpo when the compiler gains from knowing it:
it turns a mistake into a compile error, marks personal data, has a SQL or
OpenAPI form, or guards security. Money, countries, phone numbers, IBANs, VAT
numbers, safe HTML and CSV are built in ([Standard
library](19-standard-library.md)). Lists that change often or that someone
licenses, such as public holidays or airport codes, belong in packages.

### The golden rule

**A package can do nothing the app can't, and the app can do everything a
package can.** A package is a folder of an app's own code, published.

- Your app's own integrations in `shared/providers/` use the whole package
  format. The compiler treats them and `packages/` alike. Installed packages
  differ only in being locked, checked against a digest, read-only and held to
  a publishing bar.
- The app can do far more than a package: entities, actions over its data,
  routes, policies and emails.

## The package format
<!-- topic: the-package-format -->

A package is laid out as `shared/` is, and checked by the same rules.

Here is the smallest useful package: its index, one type, one library and a
test. An app keeps its own like this in `shared/providers/postcodes/v2/`. To
publish it, you put the same files in a repository, and an app that installs it
finds them in `packages/postcodes/v2/`.

`shared/providers/postcodes/v2/package.jadpo`:

```jadpo check project=format-smallest file=shared/providers/postcodes/v2/package.jadpo
/// UK postcodes: tidying them as people write them.
package Postcodes.v2 {
    licence: Licence.mit
    jadpo: "1.0"
}
```

`shared/providers/postcodes/v2/types/postcode.jadpo`:

```jadpo check project=format-smallest file=shared/providers/postcodes/v2/types/postcode.jadpo
/// A UK postcode.
public type Postcode = Text {}
```

`shared/providers/postcodes/v2/libraries/uk.jadpo`:

```jadpo check project=format-smallest file=shared/providers/postcodes/v2/libraries/uk.jadpo
/// Tidying UK postcodes.
public library uk {
    /// A postcode in capitals, with the spaces around it left out.
    function tidy(postcode: Postcode) -> Postcode {
        return Postcode(text.upper(text.trim(postcode)))
    }
}
```

`shared/providers/postcodes/v2/libraries/uk.test.jadpo`:

```jadpo check project=format-smallest file=shared/providers/postcodes/v2/libraries/uk.test.jadpo
test "a postcode is tidied" {
    assert uk.tidy(" sw1a 1aa ") == "SW1A 1AA"
}
```

### Its files

A library package can have all of these:

```text
postcodes/v2/
    package.jadpo                   the index: description, licence, lowest Jadpo version
    types/uk_postcode.jadpo         public type UkPostcode = Text { ... }
    failures/invalid_postcode.jadpo
    libraries/uk.jadpo              public library uk { parse(...)  normalise(...) }
    libraries/uk.test.jadpo         tests beside the file, as in an app
    translations/                   its own messages and failure wording
    GUIDE.md                        optional: how to use it well
    CHANGELOG.md
    surface.jadpo_record            generated
```

A provider package adds `provider.jadpo` and the folders an API needs:

```text
stripe/v2024_06_20/
    package.jadpo                          the same keys as every package
    provider.jadpo                         how the API is reached and called
    resources/payment_intents.jadpo        imported, corrections merged in
    types/payment_intent.jadpo             imported
    failures/card_declined.jadpo
    events/payment_intent_succeeded.jadpo
    actions/start_subscription.jadpo       written: several of its own calls in order
    subscribers/renewal.jadpo              written: enriches its own webhook
    libraries/tables.jadpo                 written: decoders and helpers
    provides/email.jadpo                   only when it fills a capability
    recipes/track_parcels/                 wiring examples an app copies in
    recordings/payment_intents.create.json real responses that confirm the types
    surface.jadpo_record
```

- **A file is named after what it declares,** so the index lists no files, and
  the compiler loads only what the app uses.
- **Importing again** rewrites only the imported files. What you wrote or
  corrected stays.
- **A package's tests run when it is published,** not in every app's `jadpo test`.
- **There is no `emails/` folder.** Email templates are the app's own, and that
  folder in a package is a compile error.
- **Translations** are only for library packages. An app calls one as
  `Postcodes.translations.<message>(...)`, and can reword it in its own root
  `translations/` ([Packages' text: groups, calls and the
  surface](10-configuration-and-time.md#packages-text-groups-calls-and-the-surface)).
  A provider package shows users no text, since the app maps its failures to
  its own.
- **`GUIDE.md`** says how to use the package well. Its code examples are
  compiled and run when the package is published, and `jadpo package show
  <name> --guide` prints it.

### The index: `package.jadpo`

The index gives the package's name and version, a description, and its keys:

```jadpo fragment
// packages/postcodes/v2/package.jadpo
/// UK postcodes: parsing, normalising and checking the outward code.
package Postcodes.v2 {
    publisher: "@acme"
    licence: Licence.mit
    jadpo: "1.0"
}
```

| Key | Says |
|---|---|
| `licence:` | Its licence: `Licence.mit`, `.apache_2_0`, `.bsd_2_clause`, `.bsd_3_clause`, `.isc`, `.mpl_2_0`, `.unlicense` or `.proprietary`. The public registry refuses `.proprietary` ([`publish.licence_proprietary`](../errors/publish.licence_proprietary.md)), which is for packages from git or made from another Jadpo app's API ([Packages from other Jadpo apps](#packages-from-other-jadpo-apps)) |
| `jadpo:` | The lowest Jadpo version it says it needs. Nothing compares it with the running Jadpo yet ([How the package format is read](#how-the-package-format-is-read)) |
| `publisher:` | Who publishes it in the registry, as a handle. A package used only by path or from git may leave it out. Publishing needs it ([What publishing requires](#what-publishing-requires)) |

There is no `requires:`, because packages have no dependencies.

### How the API is reached: `provider.jadpo`

A provider package has one `provider.jadpo`, which describes one API: one set
of hosts and one credential. A vendor with two APIs under different
credentials, such as Shopify's Admin and Storefront APIs, is two packages.

Only `protocol:` is always required:

| Key | Says |
|---|---|
| `protocol:` | How bodies are sent: `Protocol.json_http`, `.form_http`, `.multipart_http`, `.aws_json`. Required |
| `hosts:` | `live:` and `sandbox:`; the same host twice when the sandbox is a test credential; a host may hold one placeholder filled from a setting (`"https://{project_ref}.supabase.co"`) |
| `runs:` | A container Jadpo runs instead of a fixed host: `image:` pinned by digest, `port:` it listens on inside the container, `asks:` the outbound hosts it needs ([Services](#services)). It isn't the `runs:` on a deployable |
| `credential:` | The scheme (`CredentialScheme.bearer`, a named header, basic, AWS signing, a form field), which decides the shape of credential the app gives |
| `credential_header:` | For `CredentialScheme.header`, the named header the credential goes in alone (`"x-api-key"`); required for it and only for it |
| `credential_field:` | For `CredentialScheme.form_field`, the field of each request's form-encoded body the credential goes in (`"secret"`); required for it and only for it ([A credential in the body](#a-credential-in-the-body)) |
| `headers:` | The fixed headers every request carries, each `"Name: value"` (`["anthropic-version: 2023-06-01"]`), never one the driver writes itself |
| `oauth:` | The provider's `authorize:`, `token:` and `revoke:` addresses, the first two required, for a connection whose credential is an `OAuthGrant`, beside `credential: CredentialScheme.bearer` ([OAuth grants](#oauth-grants)) |
| `idempotency:` | `header:` (where the key goes), `window:` (how long the provider keeps a key; required), `max_length:`, the provider's error codes `in_use:` (the key's first request is still running), `reused:` (the key came with a different request) and `new_key_on:` (the first attempt failed and the key cannot be used again), and `replays_failures: true` (default false) for a provider that replays a failed answer under the same key. Left out when the API takes no key |
| `error_code:` | Where the provider's error code is in a failed response |
| `request_id_header:` | The header the provider's answers carry its own request ID in (Stripe's `"Request-Id"`), kept on each call's span as `jadpo.provider.request_id` ([Trace context and request IDs from outside](16-built-in-services.md#trace-context-and-request-ids-from-outside)) |
| `webhooks:` | `check:` (the signature scheme), `event_id:`, `event_type:`, `occurred_at:` where the body says when the event happened, `header:` for `SignatureScheme.hmac_sha256`, `handshake:` where the provider needs one, `request_id_header:`, the header each delivery carries its request ID in (GitHub's `"X-GitHub-Delivery"`), kept on the delivery's request once its signature checks, and `reply_format:`, `ReplyFormat.xml` for a provider that takes its replies as XML ([Replies in XML](#replies-in-xml)) |
| `polls:` | Operations the runtime calls on a schedule, each with a default interval and the event emitted when the answer changes |
| `erasure:` | The operation that deletes a person at the provider and the key it takes (`by:`) |
| `max_concurrent:` | How many of its calls run at once per app instance |
| `settings:` | Typed values the app gives on the connection (`message_stream:`), each with an optional `default:` |
| `imported:` | The description it was imported from, `file:`, that file's digest, `digest:`, `reviewed:`, the package's types an agent has reviewed against the provider's documentation, and `renamed:`, each name in the description that code calls by another |
| `reviewed:` | In a package written by hand, which has no `imported:`, the package's types an agent has reviewed against the provider's documentation |

**Where the API is** comes from one place:

- `hosts:` when it is on the internet;
- `runs:` when Jadpo runs it. If the connection gives `host:` as well, the
  service is already running there, and Jadpo doesn't start it;
- `host:` on the connection when the package has neither: another Jadpo app, a
  self-hosted product, or a service on Workers. A package with `hosts:` refuses
  it.

Here is a fuller package for the courier, which takes an idempotency key and
has a failure of its own:

```jadpo fragment
// packages/acme_couriers/v1/provider.jadpo
/// Acme Couriers' booking and tracking API, written from its HTML docs.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    credential: CredentialScheme.bearer
    idempotency: {
        header: "Idempotency-Key"
        window: 24h
        max_length: 255
        in_use: "idempotency_key_in_use"
        reused: "idempotency_key_reused"
    }
    error_code: "error.code"
}

// packages/acme_couriers/v1/resources/bookings.jadpo
public resource bookings {
    create: {
        method: HttpMethod.post
        path: "/v1/bookings"
        input: CreateBooking
        output: Booking
        changes: true
        idempotent: true
        failures: [SlotTaken]
        source: PackageSource.written
        docs: "https://docs.acme-couriers.example/api#create-booking"
    }
}

// packages/acme_couriers/v1/types/create_booking.jadpo
public type CreateBooking = Object {
    postcode: Text
    slot: Text
}

// packages/acme_couriers/v1/types/booking.jadpo
public type Booking = Object {
    id: Text
    collect_at: Instant {
        wire: Wire.unix_seconds
    }
}

// packages/acme_couriers/v1/failures/slot_taken.jadpo
public type SlotTaken = Failure {
    kind: FailureKind.conflict
    message: "The collection slot is no longer available."
}
```

### A credential in the body

A few providers take their secret as a field of the request's body and not in a
header. Cloudflare Turnstile, hCaptcha and Google reCAPTCHA each read it from
the form field `secret`. `CredentialScheme.form_field` sends it there:

```jadpo fragment
// packages/turnstile/v0/provider.jadpo
/// Cloudflare Turnstile's server-side validation, each request carrying
/// the widget's secret key as the form field `secret`.
provider {
    protocol: Protocol.form_http
    credential: CredentialScheme.form_field
    credential_field: "secret"
}
```

- **The body is form-encoded,** so the scheme needs `protocol:
  Protocol.form_http`. Every operation must send a body: a `GET` or a `DELETE`
  would put the secret in the address, which is logged, so it is
  [`package.operation_invalid`](../errors/package.operation_invalid.md).
- **No operation's input may have a field of that name,** which is
  `package.operation_invalid` too. The secret goes last, after the input's
  fields.
- **It shows only in the request.** The call log, a recording, a trace and a
  step's fingerprint leave the field out.
- `credential_field:` is 1 to 64 letters, digits, `_`, `-` and `.`. Anything
  else, the field missing with this scheme, or given with another, is
  [`package.provider_invalid`](../errors/package.provider_invalid.md).

### Marking a call safe to repeat

`idempotent: true` on an operation means it is safe to send again. With the
package's `idempotency:` block, that is because the provider takes a key.
Without one, it is because repeating the call changes nothing, as with a `PUT`
that replaces or a `DELETE`.

An operation of a connection whose credential is an OAuth grant also names the
scope it needs, `scope: "calendar.events"`.

### Names and failures

Inside the package you write its names bare. In the app you write them through
the package: `AcmeCouriers.Booking`, `AcmeCouriers.SlotTaken`,
`AcmeCouriers.Window.morning`, in a `match` arm too.

A failure's code, `slot_taken` from its name, is the provider's error code,
read from the place in the response that `error_code:` names. A failure can
instead give the status its provider refuses with, `wire_status:`, or the
provider's own text for it, `wire_name:` ([A provider's
failures](#a-providers-failures)).

### What is public

`public` marks what the app may use, as it marks what one domain offers another
([Project layout and modules](01-project-layout-and-modules.md)). Anything
without it may change freely between versions.

- **Resources and actions.** The app can call a `public resource` or a `public
  action` through the connection. Others can be called only by the package's
  own actions, subscribers and polls. They share the connection's names
  (`stripe.customers`, `stripe.start_subscription`), so two with one name is an
  error in the package.
- **Libraries.** `public` goes on the library, not on a function. Keep helpers
  such as decoders in a library without it.
- **Events.** The app may subscribe to a `public` event. One without `public`
  reaches only the package's own subscribers, so a package can keep a raw
  webhook to itself and publish a fuller event.
- **Everything a public declaration uses must be public too:** a failure it
  `fails` with, an operation's `failures:`, and the types in its signature.
- **An importer** marks every resource and webhook event public.

Two names that differ only in case clash, as in an app
([`naming.folded_collision`](../errors/naming.folded_collision.md)). A type
`DueDate` and a function `due_date` would both be `due_date.jadpo`, so rename
one. A type beside the function or action in its own file is allowed.

### No presets, no dependencies

**You configure a built-in driver in `app.jadpo`, never in a package.** A
vendor that speaks a driver's protocol needs only settings. Neon is the
PostgreSQL driver with its pooling mode, Gmail is the SMTP driver with its host
and port, and Cloudflare R2 is the S3 driver:

```jadpo fragment
// app.jadpo
avatars: {
    driver: Driver.s3
    host: config.r2_host
    region: "auto"
    bucket: "avatars"
    credential: {
        key_id: config.r2_key_id
        secret: config.r2_secret
    }
}
```

- **Each driver's page has the settings for common services,** as working
  connections: R2, Backblaze B2, DigitalOcean Spaces, MinIO and Amazon S3;
  Neon, Supabase and Amazon RDS; Upstash and Amazon ElastiCache; Gmail,
  Microsoft 365 and Amazon SES's SMTP; Google and Microsoft. `jadpo check`
  warns when it recognises a host that is missing one of its settings.
- **Sign-in providers are connections too.** Google, Microsoft and other OpenID
  Connect providers use `Driver.oidc`, and `sign_in: { providers: [google,
  microsoft] }` names them ([Providers](08-identity.md#providers)). GitHub has
  its own driver, `Driver.github` ([GitHub](08-identity.md#github)).
  `Driver.apple` isn't built yet.
- **A vendor with storage and an API** is a driver connection and a package.

**Packages have no dependencies.** A package can't require another, so
installing one is one folder and one line in the lock.

- The standard library already has the shared types, such as money, countries
  and phone numbers.
- A package that needs another's code includes a copy, which is checked and
  tested with the rest of it.
- If two packages have types for the same thing, convert between them at the
  call, usually in one line.

## Where packages live
<!-- topic: where-packages-live -->

`packages/` holds only packages you installed. Code you write yourself goes
elsewhere, whatever kind it is:

```text
app.jadpo
domains/
    shipping/libraries/...           the app's helpers for one domain
shared/
    libraries/...                    the app's helpers for several domains
    providers/
        acme_couriers/v1/            the app's own integration, in the package format
packages/                            installed only: in jadpo.lock, read-only
    stripe/v2024_06_20/
    postcodes/v2/
jadpo.lock
```

- **You commit installed packages.** Agents read them with the tools they
  already use, reviewers see an upgrade as an ordinary diff, and a build never
  fetches anything.
- **You can't edit them.** The compiler refuses a package whose files don't
  match its digest, a fingerprint of the files, in `jadpo.lock`.
- **Your own integrations** go in `shared/providers/<name>/<version>/`, in the
  same format, and can have everything an installed provider can. The
  connection's `domains:` still decides who may call one.
- **A `use` line shows where a name comes from.** `use packages/postcodes` is
  always installed code, and `use shared/providers/acme_couriers` is the app's
  own. To replace your own integration with an official package later, you
  change `jadpo.lock`, the folder and the `use` lines, and not the code that
  calls it.
- **To publish a package,** move it to a repository of its own. Every app then
  installs it into `packages/`, the one it started in included.

### Two versions side by side

An app can hold two versions of a package at once, for example while you move
code from one to the next. Each is in its own folder, and both are installed or
both are the app's own. While you hold two, every name carries its version,
such as `Postcodes.v3.UkPostcode`. One `use` line brings in both.

Here the app's own `Postcodes` is at `v2` and `v3`, and one action has moved across:

```jadpo check project=p71c2-side file=app.jadpo hidden
application {}
```

```jadpo check project=p71c2-side file=shared/providers/postcodes/v2/package.jadpo hidden
/// UK postcodes: reading them as people write them.
package Postcodes.v2 {
    licence: Licence.mit
    jadpo: "1.0"
}
```

```jadpo check project=p71c2-side file=shared/providers/postcodes/v2/types/uk_postcode.jadpo hidden
/// A UK postcode in standard form, such as "SW1A 1AA".
public type UkPostcode = Text {
    min_length: 5
    max_length: 8
}
```

```jadpo check project=p71c2-side file=shared/providers/postcodes/v2/types/written_postcode.jadpo hidden
/// A postcode as someone typed it.
public type WrittenPostcode = Text {
    max_length: 20
}
```

```jadpo check project=p71c2-side file=shared/providers/postcodes/v2/failures/invalid_postcode.jadpo hidden
/// The text isn't a UK postcode.
public type InvalidPostcode = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=p71c2-side file=shared/providers/postcodes/v2/libraries/uk.jadpo hidden
/// Reading UK postcodes.
public library uk {
    /// Reads a UK postcode as it is written.
    function standard_form(postcode_text: WrittenPostcode) fails InvalidPostcode -> UkPostcode {
        return attempt UkPostcode(text.upper(postcode_text)) {
            invalid: InvalidPostcode
        }
    }
}
```

```jadpo check project=p71c2-side file=shared/providers/postcodes/v3/package.jadpo hidden
/// UK postcodes: reading them as people write them.
package Postcodes.v3 {
    licence: Licence.mit
    jadpo: "1.0"
}
```

```jadpo check project=p71c2-side file=shared/providers/postcodes/v3/types/uk_postcode.jadpo hidden
/// A UK postcode in standard form, such as "SW1A 1AA".
public type UkPostcode = Text {
    min_length: 5
    max_length: 8
}
```

```jadpo check project=p71c2-side file=shared/providers/postcodes/v3/types/written_postcode.jadpo hidden
/// A postcode as someone typed it.
public type WrittenPostcode = Text {
    max_length: 20
}
```

```jadpo check project=p71c2-side file=shared/providers/postcodes/v3/failures/invalid_postcode.jadpo hidden
/// The text isn't a UK postcode.
public type InvalidPostcode = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=p71c2-side file=shared/providers/postcodes/v3/libraries/uk.jadpo
/// Reading UK postcodes.
public library uk {
    /// Reads a UK postcode as it is written, spaces around it left out.
    function standard_form(postcode_text: WrittenPostcode) fails InvalidPostcode -> UkPostcode {
        return attempt UkPostcode(text.upper(text.trim(postcode_text))) {
            invalid: InvalidPostcode
        }
    }
}
```

```jadpo check project=p71c2-side file=domains/addresses/actions/read_postcode.jadpo
use shared/providers/postcodes

/// Reads a customer's postcode, as callers did before the upgrade.
action read_postcode(
    written: Postcodes.v2.WrittenPostcode
) fails Postcodes.v2.InvalidPostcode -> Postcodes.v2.UkPostcode {
    return attempt Postcodes.v2.uk.standard_form(written)
}
```

```jadpo check project=p71c2-side file=domains/addresses/actions/read_typed_postcode.jadpo
use shared/providers/postcodes

/// Reads a customer's postcode with the next version.
action read_typed_postcode(
    written: Postcodes.v3.WrittenPostcode
) fails Postcodes.v3.InvalidPostcode -> Postcodes.v3.UkPostcode {
    return attempt Postcodes.v3.uk.standard_form(written)
}
```

While two are held, a name without its version is `package.version_needed`.
Once the old one goes, a name that still has it is `package.version_unneeded`,
whose suggested edit drops it.

If both carry translations, the app words each under a key with the version,
`postcodes_v3: { }` ([Jadpo's and packages'
text](10-configuration-and-time.md#jadpos-and-packages-text)).

### Names

A package's name is in UpperCamelCase with a version label, such as
`Stripe.v2024_06_20` or `Postcodes.v2`. Its folder is the name in
lower_snake_case, with the version below it.

- **`Stripe`, `Twilio` and `GitHub` are reserved** for official packages, none
  of which exists yet (`package.reserved_name`). Name yours something else,
  such as `StripeApi.v1`.
- **A package's name can't clash** with any domain, library, declaration or
  standard-library name in your app, or with another package. Installing one
  that clashes stops, and asks you to rename your own first, with [`jadpo
  rename`](14-tooling.md#jadpo-rename).
- **In the registry a package is `@publisher/name`,** such as
  `@acme/postcodes`. In code it is still `Postcodes.v2`, so you can't install
  two publishers' packages that share a name in code. `jadpo package add` takes
  the registry's name, and the lock records it ([The registry
  protocol](#the-registry-protocol)).

## Where packages come from
<!-- topic: where-packages-come-from -->

There are five ways to get a package. The first three install it in
`packages/`. The last two make it your app's own, in `shared/providers/`:

| Where it comes from | What you do | Use it for |
|---|---|---|
| The registry at jadpo.dev | `jadpo package add @jadpo/resend` | A public package, such as [one of Jadpo's own](#jadpos-own-packages) ([The registry](#the-registry)) |
| A folder | `jadpo package add ../postcodes` | A package you have on your machine |
| A git tag | `jadpo package add github.com/acme/postcodes@v2.1.0` | A package in a repository of its own, with `package.jadpo` at the repository's root ([Private packages come from git](#private-packages-come-from-git)) |
| An OpenAPI document | `jadpo package import openapi orders.json --as Orders.v1` | An API that publishes one ([An importer](#an-importer)) |
| By hand | Write the files in `shared/providers/<name>/<version>/` | An API that publishes only HTML docs ([Written by hand](#written-by-hand-when-there-is-no-specification)) |

The registry, a folder or a tag is read once, when you add or update the
package. Your app then holds its own copy to commit, pinned in `jadpo.lock`
with its source and digest.

`@jadpo/resend` is the package `resend` published by `@jadpo`. Without a
publisher, `jadpo package add resend` means Jadpo's own. A name the registry
doesn't have is
[`install.not_in_registry`](../errors/install.not_in_registry.md), and nothing
is installed.

### Jadpo's own packages

Jadpo publishes four packages, each from its own repository under
[jadpo-dev](https://github.com/jadpo-dev):

| Package | In code | What it does |
|---|---|---|
| `@jadpo/resend` | `Resend.v1` | Sends your app's email |
| `@jadpo/open-ai` | `OpenAi.v1` | Answers your app's [model calls](21-ai.md) |
| `@jadpo/anthropic` | `Anthropic.v1` | The same, with Anthropic's models |
| `@jadpo/amazon-sqs` | `AmazonSqs.v2012_11_05` | Receives from a queue |

For Stripe, Twilio, GitHub or any other provider, use the importer or write
your own.

This adds Resend's, run in your project's folder:

```sh
jadpo package add @jadpo/resend
```

[Use a package from the
registry](../guides/22-use-a-package-from-the-registry.md) shows what it
prints. `jadpo check` and `jadpo build` then read only your app's copy, in
`packages/resend/v1/`, and never go online.

Resend's connection takes the key, and the host too, since the package doesn't
fix one:

```jadpo fragment
// app.jadpo
application {
    connections: {
        mail: {
            package: Resend.v1
            credential: config.resend_api_key
            host: config.resend_address
        }
    }
    email: {
        connection: mail
        from: config.mail_sender
    }
}

// config.jadpo
config {
    mail_sender: Email
    resend_address: Url {
        default: "https://api.resend.com"
    }
    resend_api_key: Text {
        secret: true
    }
}
```

### The registry

The registry at jadpo.dev holds public packages of both kinds. Find one with
`jadpo package search <words>`, or on
[jadpo.dev/packages](https://jadpo.dev/packages).

Packages are Jadpo source, with no native code and no install script. Nothing
in one runs when it is installed, and its code runs only when started ([What
package code may do](#what-package-code-may-do)). A malicious package could
still name the wrong host, or say that an unsafe call is safe to repeat. So
hosts and every package change appear in the approval report, which a person
signs off before a release. A registry package has a verified publisher, so it
doesn't need the acceptance that one from git does ([Installing
safely](#installing-safely)). More is in [The public
registry](#the-public-registry).

### An importer

`jadpo package import <format> <file>` turns a published description of an API
into your app's own integration, in `shared/providers/<name>/<version>/`. It
runs once, offline. Only `openapi` works today, and the others stop with
`toolchain.not_built_yet`:

| Format | Typical source | What it gives |
|---|---|---|
| `openapi` | Most REST APIs (Stripe, Twilio, GitHub), and every Jadpo API | Operations, types, error responses; from a Jadpo app, exact (its `x-jadpo` fields) |
| `smithy` | AWS, one model per service | The same, plus AWS's protocols and signing |
| `postman` | A provider's published Postman collection | Operations and example bodies; types inferred from examples |
| `har` | A browser or proxy capture of real traffic | Operations and real responses; values stripped, shapes kept |
| `dts` | The provider's official TypeScript SDK (`.d.ts` files) | Exact types and SDK method names; no HTTP method or path, so the agent adds those from the docs |

For example, `jadpo package import openapi ../orders/build/openapi/main.json
--as Orders.v1` reads a local file and names the package. [How the OpenAPI
importer reads a document](#how-the-openapi-importer-reads-a-document) has the
details.

Your agent then fills in what the source leaves out: which calls change
something, which are safe to repeat, the errors' names, and how values are
written. OpenAPI often says only `integer` for a time in seconds. A person
reviews that diff.

Your corrections stay in the package. Importing again merges into it and never
overwrites them, as an [OpenAPI
Overlay](https://spec.openapis.org/overlay/v1.0.0) does.

### Written by hand, when there is no specification

Many APIs publish only web pages. For these, your agent writes the package
files from the docs, in the same format an importer gives. The checks, the
fakes and the review are the same too. Write only the operations your app uses:
you can start with one.

List the types your agent has reviewed in `provider { }`'s own `reviewed:`.

### Mapping imported types to standard types

An imported description often doesn't say what a field means: OpenAPI's
`integer` may be pence, seconds or a count. A package's public types should use
the standard types, such as `Money` and `Instant`, where one fits ([Standard
library](19-standard-library.md)). An import gets there in steps, and never
guesses silently:

1. **Exact formats are mapped.** OpenAPI's `date-time` becomes `Instant`,
   `date` `CalendarDate`, `email` `Email`, `uri` `Url`, `uuid` `Uuid`, `ipv4`
   and `ipv6` `IpAddress`, and lists of ISO 4217 or ISO 3166 codes `Currency`
   or `Country`.
2. **Likely ones are spotted by shape and name.** An `amount` beside a
   `currency` looks like `Money`, `lat` and `lng` like a `Point`, and an
   integer called `created` or `*_at` like an `Instant` in seconds. The app
   sees only the standard type: Stripe's `amount: 1050, currency: "gbp"`
   becomes `Money`, with the field's `wire_parts:` ([Decoding](#decoding)).
3. **Uncertain ones are errors to settle.** Each is
   `package.standard_candidate` on that field. Your agent confirms it against
   the docs and swaps the type, or declines it with a reason, which `jadpo
   approval` shows.
4. **Your agent reviews the package once.** It goes through every imported type
   your app reaches against the provider's documentation. It uses a standard
   type wherever one fits, says how undocumented values are written, and marks
   which calls change something and which are safe to repeat.
5. **Real answers confirm it.** An operation your app calls stays unconfirmed
   until `jadpo package record` has checked a sandbox answer against it
   ([Provenance and confirmation](#provenance-and-confirmation)).
6. **The ordinary check still applies.** A field that looks like a standard
   type and isn't one is `type.standard_exists`, as in any code.

The import prints what it mapped, what it isn't sure of, what to review and
which operations are unconfirmed, with `--json` for agents.

#### Reviewing the types

The review covers only the operations your app calls and the types they reach,
not the whole description (Stripe's has 1,180 types). It grows when your app
calls something new. The agent marks a type as reviewed by listing it in
`imported:` in `provider.jadpo`: `reviewed: [Charge, Shop]`, each of the
package's own types once (`package.provider_invalid`).

`jadpo check` still passes with types left to review, and lists them:

> ```text
> $ jadpo check
> To review
>   Go through each type against the provider's documentation, then add it to
>   `reviewed:` in its package's `provider.jadpo` (agent)
>     Tidepay.v2024_06_20  Charge, ChargesGetChargesInput, Shop; 0 of 3 reviewed
>
> Not yet confirmed
>   Record each with `jadpo package record`, which checks a sandbox answer
>   against its types (agent)
>     payments.charges.get_charges
>
> ✓ checked  3 to review · 1 unconfirmed · 9 files
> ```
>
With `--json`, every call and type is under `providers`. The same is written to
`build/report/providers.md` and `.json`, for `jadpo approval` to show a person
what ships unreviewed or unconfirmed. Publishing needs every public type
reviewed.

Importing again keeps `reviewed:`, except for a type the description added to,
which the summary lists under "To review again".

### Provenance and confirmation

Every operation says where it came from:

| `source:` | Meaning | Also records |
|---|---|---|
| `PackageSource.imported` | From a published description (OpenAPI, Smithy, Postman, `.d.ts`, GraphQL introspection later) | `provider.jadpo`'s `imported:` names the file and its digest |
| `PackageSource.written` | Written from the provider's docs | `docs:` with the page's URL |

An operation is **confirmed** when a real answer has been checked against it.
`jadpo package record <connection> <resource>.<operation>` does that. It calls
the provider's sandbox once, with the credential from `.env.local` and the
input you give as `--input`, written as a route's body is:

> ```text
> $ jadpo package record couriers bookings.create --input '{"postcode": "N1 9GU"}'
> ✓ Recorded `couriers.bookings.create` from the sandbox
>     sent    POST https://sandbox.acme-couriers.example/v1/bookings
>     answer  decodes as Booking
>     values  2 placeholders, 2 kept as sent
>     file    shared/providers/acme_couriers/v1/recordings/bookings.create.json
>
> ✓ operation recorded  AcmeCouriers.v1 bookings.create · confirmed
>
> → jadpo test  decodes the recording with every decoder
> ```
>
> ```json
> {
>   "data": {
>     "collectAt": "{Instant}",
>     "id": "{Text}",
>     "status": "booked",
>     "window": "PM"
>   }
> }
> ```
>
It keeps the answer in the package, as
`recordings/<resource>.<operation>.json`. Only the members the type declares
are kept. Plain text and numbers are replaced by a placeholder naming their
type, and what the package decodes is kept as sent. From then on `jadpo test`
decodes every recording with every decoder ([Recording
errors](#recording-errors)).

If the operation has no `output:` yet, its type is written from the answer first.

It refuses a connection that is live, or whose credential nothing sets, before
anything is sent (`recording.refused`). It keeps nothing from a refusal, or
from an answer that doesn't fit (`recording.failed`):

> ```text
> $ jadpo package record couriers bookings.create --input '{"postcode": "N1 9GU"}'
> error: The sandbox's answer to `couriers.bookings.create` doesn't decode as `Booking`
>   reason: Reading it found `variant` on `status`: the operation's types and the provider disagree, so a real call would fault. Nothing was recorded.
>   next: Correct `Booking` against the answer and the provider's documentation, then run it again (agent)
>   rule: recording.failed
>   help: https://jadpo.dev/docs/errors/recording.failed
> ```
>
An unconfirmed written operation is allowed in every build. The approval report
flags it, and CI needs a passing contract run against the sandbox for it
([Tests and fakes](#tests-and-fakes)). [Recordings](#recordings) has the
details.

### Installing safely

`jadpo package add` compiles the package, works out its surface from the code,
and refuses one that differs from its committed `surface.jadpo_record`
(`install.surface_mismatch`). Only then does it copy the package into your app.
`update` does the same.

> ```text
> $ jadpo package add github.com/acme/postcodes@v2.1.0
> ✓ Added Postcodes.v2 2.1.0
>     folder   packages/postcodes/v2
>     source   git github.com/acme/postcodes tag v2.1.0
>     surface  matches its code
>
> ✓ package added  Postcodes.v2 2.1.0 · 1 function · 2 types · 1 failure
>
> → jadpo package show postcodes  shows what it offers
> ```

`update` moves a package to its newest release, and shows what changed for you
to review ([Review and records](18-records-and-manifest.md)):

> ```text
> $ jadpo package update postcodes
> ✓ Updated Postcodes.v2 from 2.0.0 to 2.1.0
>     folder   packages/postcodes/v2
>     source   git github.com/acme/postcodes tag v2.1.0
>     surface  matches its code
>
>   Changes since 2.0.0
>     + type OutwardCode
>
> ✓ package updated  Postcodes.v2 2.1.0 · 1 added
>
> → jadpo check  checks the app against 2.1.0
> ```

`remove` takes out one the app no longer uses (`install.in_use`). [How packages
are installed and linked](#how-packages-are-installed-and-linked) has the
details.

The lock records each package's version, digest and source:

| Source | Came from |
|---|---|
| `registry` | The public registry |
| `git` | A repository, its tag and the tag's commit |
| `path` | A folder, relative to your project |
| `app` | Another Jadpo app's folder or address ([Packages from other Jadpo apps](#packages-from-other-jadpo-apps)) |
| `link` | A live checkout, during development ([Trying it in an app before publishing](#trying-it-in-an-app-before-publishing)) |

A public package can never stand in for a git one. Descriptions and `GUIDE.md`
are written by the author and checked by nobody, so nothing that matters for
safety relies on them.

#### Packages from git need a person's yes

Nobody has verified who publishes a package from git. So the change that
installs a third party's needs a person's acceptance: `AcmeCouriers.v1:
PackageChange.git_source`
([Acceptances](18-records-and-manifest.md#acceptances)).

To skip that for your own company's repositories, list where they are:

  ```text
  packages: {
      own_sources: ["github.com/acme/", "git.acme.example/platform/"]
  }
  ```

Everything else about such a package is still reviewed. Adding an entry, or
widening one, needs an acceptance too, `"github.com/acme/":
PolicyChange.own_source_added`, so an agent can't let a stranger's repository
in. Removing or narrowing one doesn't, nor does adding one below an entry
already there. The list is kept in `access.jadpo_record` as `own_source` lines.

An entry must be a lower-case host and a path that ends in `/`
(`package.own_source_invalid`). `github.com/` alone would let in every
repository there. When it isn't clear that a repository is under an entry, it
isn't:

| Against `github.com/acme/` | Under it? | Why |
|---|---|---|
| `github.com/acme/postcodes`, `github.com/acme/tools/postcodes` | Yes | Below the entry |
| `github.com/acme/postcodes.git`, `https://github.com/acme/postcodes`, `ssh://git@github.com/acme/postcodes`, `git@github.com:acme/postcodes.git` | Yes | The same repository, as git reads it |
| `GitHub.com/acme/postcodes` | Yes | A host's name has no case |
| `github.com/Acme/postcodes` | No | A path keeps its case, since many servers tell the two apart |
| `github.com/acme-evil/postcodes`, `github.com/acme` | No | Whole path parts only, and strictly below the entry |
| `github.com:8443/acme/postcodes` | No | Another server. An entry can name a port: `git.acme.example:8443/platform/` |
| `github.com@evil.example/acme/postcodes`, `https://token@github.com/acme/postcodes` | No | An account in the address, other than ssh's `git` |
| `github.com/acme/../evil/postcodes`, `github.com/acme/%2e%2e/evil/postcodes` | No | Nothing is resolved or unescaped |
| `http://github.com/acme/postcodes`, `git://…`, `file://…` | No | They prove nothing about who answers |

## A package's surface
<!-- topic: the-surface -->

A package's surface is everything it offers an app, in one file you can read.
`jadpo package show <name>` prints it, for an installed package or your app's
own integration:

> ```text
> $ jadpo package show postcodes
> UK postcodes: reading them as people write them.
>   package   Postcodes.v2
>   kind      library
>   version   2.1.0
>   source    path ../postcodes
>   licence   mit
>   jadpo     1.0
>   folder    packages/postcodes/v2
>
> Facts
>   kind      library, pure
>   storable  EnteredPostcode, UkPostcode
>   failures  uk.tidy: InvalidPostcode
>
> Functions
>   uk.tidy          (entered: EnteredPostcode) fails InvalidPostcode -> UkPost…
>
> Types
>   EnteredPostcode  Text { max_length: 20 }
>   UkPostcode       Text { min_length: 5, max_length: 8 }
>
> Failures
>   InvalidPostcode  invalid_value
>
> ✓ Postcodes.v2  1 function · 2 types · 1 failure
>
> → jadpo package show postcodes uk.tidy  shows one in full, with its file
> ```

`jadpo package show <name> <declaration>` prints one operation, type or
function with its description and file. `--guide` prints `GUIDE.md`, and
`--json` gives the same for tools.

A surface lists every public type, failure, function and recipe. For a provider
it also lists its operations, its public actions and the operations each calls,
its hosts or container, its credential, settings and polls, and the
capabilities it fills.

### Read as a diff

The compiler writes the surface to `surface.jadpo_record`, beside
`package.jadpo`, as plain text in the format of [the public API
record](07-http.md#the-public-api-record):

> ```text
> // Generated by Jadpo from this package's code; update it with `jadpo package check`, never by hand.
> record surface 1
>
> package Postcodes.v2
>     /// UK postcodes: reading them as people write them.
>     file package.jadpo
>     kind library
>     version 2.0.0
>     licence mit
>     jadpo 1.0
>
> function uk.tidy
>     /// Reads a postcode in upper case.
>     file libraries/uk.jadpo
>     signature (entered: EnteredPostcode) -> UkPostcode
>     fails InvalidPostcode
>
> type EnteredPostcode = Text
>     /// A postcode as someone typed it.
>     file types/entered_postcode.jadpo
>     max_length: 20
>
> type UkPostcode = Text
>     /// A UK postcode in standard form, such as "SW1A 1AA".
>     file types/uk_postcode.jadpo
>     max_length: 8
>     min_length: 5
>
> failure InvalidPostcode
>     /// The text isn't a UK postcode.
>     file failures/invalid_postcode.jadpo
>     kind invalid_value
>     code invalid_postcode
> ```

You commit installed packages, so an upgrade's pull request has this file's
diff. A reviewer reads "removed `bookings.cancel`, new failure
`PostcodeNotServed`" ([Review and records](18-records-and-manifest.md)). Each
entry names its file, so an agent reads the surface first and opens only what
it needs.

### Generated, never written by hand

`jadpo package check` writes a package's surface, and `jadpo check` writes the
surface of your app's own integrations into
`build/providers/<name>/<version>/`. `add`, `update` and the registry refuse a
surface that doesn't match the code. To change a description, change the `///`
comment in the source.

### It decides the version

Publishing compares the new surface with the last release's, and refuses a
breaking change without a new major version. A breaking change is a public name
removed, a field's type changed or a new failure. [How the surface and the
publishing bar work](#how-the-surface-and-the-publishing-bar-work) has the
details.

## Developing and publishing a package
<!-- topic: developing-and-publishing-a-package -->

[Publish a package](../guides/23-publish-a-package.md) does the whole job,
start to finish.

A package lives in its own repository. To start one, run `jadpo package new
<Name> --library` or `--provider` ([`jadpo package
new`](14-tooling.md#jadpo-package-new)). It writes the package format, a
`GUIDE.md`, `recipes/`, and a `sample/` app that the recipes and tests run
against, with a small example of each to replace. It passes `jadpo package
check` as written. Its licence is `Licence.proprietary` until you choose
another, and `--publisher` names its publisher.

### Developing it

- `jadpo test` runs the package's tests, the examples in its descriptions, its
  decoders against its recordings, and its recipes in `sample/`.
- `jadpo package record` and `conform` work against the provider's sandbox.
- `jadpo package check` runs everything publishing needs, writes
  `surface.jadpo_record`, and compares it with the surface at the previous tag.

### Trying it in an app before publishing

`jadpo package link <folder>` makes the app use a live checkout in place of the
installed version:

> ```text
> $ jadpo package link ../postcodes
> ✓ Linked Postcodes.v2 to ../postcodes
>     checkout   ../postcodes
>     installed  2.1.0, restored by jadpo package unlink postcodes
>
> ✓ package linked  Postcodes.v2 · the app checks against it
>
> → jadpo package unlink postcodes  goes back to the installed version before you push
> ```

From then on `jadpo check`, `test` and `dev` read the checkout's files, and
show its problems at the checkout's paths. The installed copy stays in
`packages/`, and `jadpo package unlink postcodes` goes back to it.

A link can't ship. `jadpo build` refuses one, and so do `jadpo check` and
`jadpo test` when `CI` is set (`install.link_refused`).

### Private packages come from git

`jadpo package add github.com/acme/acme-pricing@v2.1.0` installs a private
package. A version is a git tag, which the package's CI adds only after `jadpo
package check` passes. Whoever can read the repository can install it. There is
no private registry and no `jadpo login`.

### Public packages

A public package goes to the registry from a tag in a public git repository
([Releasing](#releasing)). Before your first release, sign in on jadpo.dev,
choose your publisher name (the `@name` your packages are under), add the user
or organisation that holds your repositories, and add a passkey.

Each release is then:

1. `jadpo package check`, then commit what it writes.
2. `git tag v<version>` and `git push origin v<version>`.
3. `jadpo package publish`, which asks the registry to fetch, build and test
   that tag, and waits for the answer.
4. On your account page on jadpo.dev, the version is listed under "Ready to
   publish". Open it and publish it with your passkey. Anyone can install it
   from then on.

[Publish a package](../guides/23-publish-a-package.md) goes through it from an
empty folder.

### What publishing requires

`jadpo package check` runs these checks, and `jadpo package publish` runs them
again. Your app's own integrations and libraries skip them.

| Row | What it needs |
|---|---|
| `compiles` | No errors and no warnings, `type.standard_exists` and, for a provider, `package.standard_candidate` among them |
| `described` | A `///` description on every public type, failure, library and function (`publish.description_missing`), and on every public message |
| `reviewed`, for a provider | Every public type reviewed against the provider's documentation (`publish.type_unreviewed`) |
| `examples` | An example in the description of every public function (`publish.example_missing`), which compiles and holds (`publish.example_failed`), and an example or a test that shows each failure |
| `tests` | The package's own tests pass |
| `behaviour` | The last release's examples and tests still hold, or the changelog says why not ([The changelog](#the-changelog)) |
| `decoders` | Every decoder decodes every recording, and a field's `decode:` and `encode:` undo each other |
| `recipes` | Every recipe compiles and passes its tests in `sample/` |
| `version` | The version fits the surface's changes (`publish.breaking_change`). The last tag is compared, or the release `--previous` names |
| `changelog` | A section for the version that says why, below the list of changes that Jadpo writes (`publish.changelog_missing`) |
| `wording`, with translations | Complete wording in every language the package ships ([Packages' text in an app](10-configuration-and-time.md#packages-text-in-an-app)) |
| `publisher` | `publisher:` in the index (`publish.publisher_missing`) |
| `licence` | A licence from the fixed list. The registry refuses `.proprietary` (`publish.licence_proprietary`) |

A private package's CI runs `check` too, so `check` passes one with no
publisher or a proprietary licence. Only `verify` and `publish` refuse those.

An operation that takes a `Password` passes, and shows in the surface. The app
that calls it answers for that ([Sending a password to a
provider](19-standard-library.md#sending-a-password-to-a-provider)).

> ```text
> $ jadpo package check
> Facts
>   kind       library, pure
>   publisher  @acme
>   storable   OutwardCode, UkPostcode, WrittenPostcode
>   failures   uk.tidy: InvalidPostcode
>
> Changes since 2.0.0
>   + added  type OutwardCode
>
> Publishing bar
> ✓ compiles      passed                        no errors
> ✓ described     passed                        every public declaration
> ✓ examples      passed                        2 examples, every failure shown
> ✓ tests         passed                        3 tests
> ✓ behaviour     passed                        all 5 from 2.0.0 hold
> ✓ version       passed                        2.1.0, 1 added since 2.0.0
> ✓ changelog     passed                        2.1.0 says why
> ✓ publisher     passed                        @acme
> ✓ licence       passed                        mit, from Jadpo 1.0
>
> ✓ Wrote surface.jadpo_record and CHANGELOG.md
>
> ✓ package check passed  Postcodes.v2 2.1.0 · 9 passed
>
> → git tag v2.1.0  tags the release once surface.jadpo_record is committed
> ```
>
An example is the body of a test, written in the description:

> ```text
> /// Reads a postcode in upper case.
> ///
> /// ```jadpo
> /// var postcode: UkPostcode = attempt uk.tidy("sw1a 1aa")
> /// assert postcode == "SW1A 1AA"
> /// assert uk.tidy("x") fails InvalidPostcode
> /// ```
> function tidy(entered: EnteredPostcode) fails InvalidPostcode -> UkPostcode {
> ```

Jadpo writes the list of changes in the changelog, and you write why beneath it:

> ```text
> # Changelog
>
> ## 2.1.0
>
> - added type `OutwardCode`
>
> Reads the outward code, for delivery zones.
>
> ## 2.0.0
>
> - first release
>
> UK postcodes, read as people type them.
> ```

## The public registry
<!-- topic: the-public-registry -->

The registry at jadpo.dev holds public packages of both kinds. This topic is
for people who publish, or who want to know what the registry checks. To
install a package, read [Where packages come from](#where-packages-come-from).

Most attacks on package registries can't happen here. Nothing in a package runs
when you install or build, packages have no dependencies, your app commits the
exact source it runs, and a package declares every host it reaches. What is
left is a hijacked or hostile publisher whose code returns wrong values, or
sends data to a host it may already reach. The rules below deal with that.

Every package is compiled and checked by the **verifier**, the `jadpo` tool in
a container, before anyone can install it.

### Names and publishers

- **A registry name is `@publisher/name`.** The second part comes from the name
  in code: `AcmeCouriers` under `@acme` is `@acme/acme-couriers`. Jadpo's own
  are `@jadpo/…`, marked `official`.
- **`package.jadpo` names its publisher,** and only that publisher's releasers
  can confirm a release. So nobody can publish a fork as the original. A fork
  names its own handle and is its own package.
- **A name is never reused,** after a yank, a takedown or a publisher leaving.
  A name close to another publisher's popular one, or to a reserved brand,
  needs Jadpo's approval.
- **A provider's own package is marked so.** A publisher proves that it holds a
  domain with a DNS record. When every host of a package is under that domain,
  such as `@stripe/stripe` reaching only `api.stripe.com`, `jadpo package add`,
  `show` and `search` say so. A reserved brand name goes only to whoever proved
  the brand's domain, or to `@jadpo`.

A publisher is a person or an organisation. In an organisation, owners manage
members and packages, releasers confirm releases, and other members see pending
ones. With two owners, changing the owners needs both their passkeys. A package
with one releaser says so on its page.

You sign in by magic link or passkey, and later with Google or GitHub.
Publishing, confirming, cancelling, yanking, marking a release urgent and
changing members always need a passkey. You can keep several.

### Releasing

A release is made from a tag in any public git repository reached over HTTPS.
You can't upload one, and there is no publishing token to steal.

1. `jadpo package publish`, or the page on jadpo.dev, asks the registry to
   publish a repository at a tag. It needs no sign-in, because nothing goes
   live without a releaser.
2. The verifier fetches the tag's commit. Then, with no network, it checks that
   it holds only Jadpo source and the package's text files, is within the size
   limit, and passes [what publishing requires](#what-publishing-requires).
   Everything the registry shows about the release comes from that source.
3. **A releaser publishes it with a passkey,** on a page that shows its
   version, surface diff, changelog and facts.
4. It goes live, and its digest is added to the public log.

**Releases that need no passkey.** A package can opt into automatic release, 24
hours after a release goes pending. Every member is told, and any can cancel
it. It applies only to a release that isn't a new major version, and adds no
host, no new place personal data is sent and no new call that changes
something.

**Who may release.** Any releaser can confirm. A new one waits seven days
first, and every member is told they were added. Removing one takes effect at
once.

**A release that isn't its publisher's to make is refused**
([`publish.publisher_mismatch`](../errors/publish.publisher_mismatch.md)). That
is when the repository's earlier releases are another publisher's, when the
package's name is released from another repository, or when `package.jadpo`
names someone other than the publisher who holds the repository or asked on
jadpo.dev. An owner can move a package to another repository on its page, with
a passkey.

**A tag that moves** to another commit is reported to the publisher. The
registry keeps the source of the commit that was confirmed.

**Handing a package on.** An owner may name a successor. The successor can
claim the package once the owner hasn't signed in for six months, after the
owner is emailed and has 30 days to refuse. Every app sees the change of
publisher in its next update, and the three-day wait below starts again.
Without a successor, Jadpo never gives a package to anyone. It can be marked
unmaintained, and someone can publish a fork under their own name.

### What a release shows

The verifier works out these **facts** from a release's compiled code:

| Fact | From |
|---|---|
| Kind, and whether it is pure | The package's folders and what its code does |
| Who publishes it | `publisher:` in `package.jadpo` |
| Each host, and the operations that reach it | `provider.jadpo` and each operation |
| Which calls change something at the provider | Each operation |
| Which personal data reaches which host, and which fields never hold any | `personal:` marking followed to each operation that sends it, and each field labelled `personal: none` ([What a package sends](15-personal-data.md#what-a-package-sends)) |
| Whether it declares an `erasure:` call | `provider.jadpo` ([Erasure at providers](15-personal-data.md#erasure-at-providers)) |
| Types an app may store | Its library types |
| Failures, per operation and function | The surface |
| Confirmed operations, and the last passing contract run | Recordings and scheduled runs |
| Whether it conforms to each capability it fills | Each suite, run against its recordings and pinned to the digest ([Proving a package works](#proving-a-package-works)) |
| The Jadpo releases it compiles and passes its tests with | The compatibility runs |
| Standard types it could use and doesn't | `package.standard_candidate` |

- **There is no score.** Each line is a fact, or a check that passes or fails.
  There are no ratings or reviews, and downloads don't affect the order of
  search results.
- **You see the same facts everywhere:** in `jadpo package check`, on the
  pending release, on the package's page and in `jadpo package show`.
- **A model writes an account of the package** in plain words, labelled as a
  model's, from its source and examples. It is checked against the surface and
  the facts, and written again if it names something the package doesn't have.
  A model also reads each release's diff, and flags to Jadpo what the facts
  can't show, such as a new literal that looks like an account number. It never
  decides anything.
- **Reports** of a security problem go privately to the publisher and Jadpo,
  and suspected malware goes to Jadpo. Issues stay in the package's repository.
- **An app can report answers a package can't decode,** by setting
  `report_decode_failures: true` in `application { }`'s `packages:`. Its
  scheduled contract run then sends the shape that failed and never the values
  ([`POST decode-failures`](#the-registry-protocol), [Reporting what a package
  can't decode](#reporting-what-a-package-cant-decode)).

### The changelog

`CHANGELOG.md` is written from the release's **change record**. Each entry
names a declaration and what happened to it: added, removed, a changed type, a
new failure, a new host, personal data sent somewhere new, a field's label
moved from a category to `personal: none`, or changed behaviour. The author
writes only why.

**Changed behaviour** is found by running the previous release's examples and
tests against the new code. Each one that now fails is an entry. A minor or
patch release with one is refused, unless the author marks it as a fix with a
line under the new version's list: ``Fix `uk.parse`: why it had to change``.

### Search

You can search in your own words. Search reads each package's written account,
its descriptions and examples, and an account of each public function. It
matches exact words and meaning, and a result names the function that answers
you.

- **The standard library is searched too, and comes first,** so you find out
  what Jadpo has built in.
- **`--from` and `--to` search by type,** when you know the types you have and
  want. The tool reads the types from your app, and sends only their shapes,
  never your source.
- **Results are ordered** by how well they fit, then by the facts.

### Installing and updating from the registry

The rules in [Installing safely](#installing-safely) all apply. These are for
the registry alone.

**Installing.** `jadpo package add @acme/postcodes` installs that exact name or
stops, and never picks a near match. It shows the publisher, whether they are
verified, the package's age and its facts. It takes the newest release that
isn't yanked or a pre-release, or the one `--to` names. Without a publisher,
`postcodes` means Jadpo's own, `@jadpo/postcodes`, or nothing
(`install.not_in_registry`).

**Checking the log.** Every digest is checked against the public log, so the
registry can't give one app different code from another.

**Updating waits three days.** `jadpo package update <name>` takes the newest
release of the same major version that is at least three days old, and names
the newer ones it skipped. That leaves time for someone to notice a bad
release. `--to <version>` takes one at once, after showing its facts.

**Urgent releases skip the wait.** A releaser marks a release urgent, with a
reason and a passkey. The registry publishes an advisory against the versions
it fixes, and `update` takes it at once and says why. Under a new publisher the
mark doesn't skip the wait.

**What you review before an update** ([Package
upgrades](18-records-and-manifest.md#package-upgrades)) also shows a new
publisher or owner, and the change record. When a package was handed to another
publisher, `update` follows it to its new name there, and the three days start
again.

**Fixing a package yourself.** Copy it into `shared/providers/` and change it
there. The format is the same.

### Yanks, takedowns and advisories

- **A release never changes.** A publisher can't alter or delete one. They can
  yank it: new installs refuse it, and apps that have it keep working. Jadpo
  removes a release only for malware or a legal order, and leaves a record of
  why.
- **An advisory names declarations and versions,** such as
  `Postcodes.uk.parse`, 2.0.0 to 2.1.2. `jadpo package audit` lists the
  advisories against your app's packages, and says whether your app reaches
  each one. Run it in CI: an advisory your app reaches fails it
  (`package.advisory`), and any other is only listed. It goes online, which
  `jadpo check` and `build` never do.
- **Copies are tracked.** Packages copy code and don't depend on each other, so
  an advisory also names the packages that carry a copy, and their publishers
  are told.

### Compatibility with Jadpo releases

Every package is compiled and tested against each Jadpo release. A package's
page lists the ones it works with, and its author has nothing to do. When a
release breaks a package, its publisher is told the errors. Doing the same with
pre-releases, and telling the publisher what `jadpo fix` would change, [aren't
built yet](#not-built-yet).

### Developing for the registry

- `jadpo package check` prints the facts, the version and the change record
  exactly as the registry will show them.
- `jadpo package preview` shows the package's registry page on your machine.
- `jadpo package publish --dry-run` runs the verifier on the pushed tag's
  commit and publishes nothing. Like `publish`, it runs the checks here first.
  The checkout must be the tag's commit, unchanged, with the same tag on
  `origin` (`publish.not_at_tag`).
- The verifier checks with the Jadpo release the package declares and with the
  newest.

### Not built yet

These parts of this topic aren't built yet:

- compatibility runs against Jadpo's pre-releases, and telling a publisher what
  `jadpo fix` would change;
- signing the log's heads;
- keeping and showing the reports that apps' contract runs send;
- proving a domain, and the mark of a provider's own package.

Publisher accounts are open to a short list of people for now. Anyone can
search and install.

## The registry protocol
<!-- topic: the-registry-protocol -->

This is how the `jadpo` tool talks to the registry. You need it only to build a
registry, or a tool that reads one.

It is JSON at `https://jadpo.dev/registry/v1/`, with failures in the [failure
envelope](07-http.md), and its version is in its path. Reads need no sign-in.
The `jadpo` tool never signs in, because nothing it can send makes a release
live.

| Request | Answers |
|---|---|
| `GET packages/@{publisher}/{name}` | The package: description, kind, code name and label, publisher (verified, official), maintained or its successor, and each release's version, digest, time, and whether it is yanked or urgent |
| `GET packages/@{publisher}/{name}/releases/{version}` | One release: repository, tag, commit, digest, its `surface.jadpo_record`, facts, change record, written account, compatible Jadpo releases and its index in the log |
| `GET archives/{digest}` | The release's files as a tar archive whose files, unpacked, have that digest, as the lock computes it |
| `GET log/head` | The log's size and root hash |
| `GET log/signed-head` | The log's size and root hash, with the `key` that signed them and its `signature` |
| `GET log/proof/{digest}?size=` | The release's log entry, its index and the hashes that prove it is in the log of that size |
| `GET log/consistency?from=&to=` | The hashes that prove the log of size `to` extends the log of size `from` |
| `GET search?q=&from=&to=&kind=` | Ranked results, the standard library's first, each naming a package and declaration, with why it matched |
| `POST advisories/query` | Given installed packages and versions, the advisories against them, each naming its declarations, versions and the packages carrying copies |
| `POST fingerprints/query` | Given `prefixes`, each the first five hex digits of a source fingerprint, every public function and action of a release that isn't yanked whose `source` fingerprint starts with one: its `package`, `version` (the newest with that fingerprint), `declaration` and `source` |
| `POST decode-failures` | Given a `package`, `version`, `operation` and the `shape` of an answer its scheduled contract run couldn't decode, keeps the report and answers its `id` |
| `POST releases` | Given a repository, a tag, `dry_run` and optionally `publisher`, starts a release (or a dry run) and answers its id |
| `GET releases/{id}` | Its state (`verifying`, `failed` with the bar's rows, `pending`, `cancelled`, `live`), with its facts and change record once checked |

#### Names, fields and status codes

- **A placeholder fills a whole segment,** so `{publisher}` is the handle with
  its `@`. Each part of a name is lower-case letters and digits, starting with
  a letter, with single `-`s between them, at most 39 characters.
- **Every field is always sent,** as `null` where it has no value. Sizes and
  indexes are JSON numbers.
- **A release's facts** are the table in [What a release
  shows](#what-a-release-shows). The Jadpo releases it works with are a field
  of the release and not of its facts, since they grow later. `publisher` is
  `null` where `package.jadpo` names none, which only a failed release can
  have.
- **A change record's entry** has a `declaration`, a `kind` (`function`,
  `type`, `provider`), a `change` (`added`, `removed`, `retyped`,
  `new_failure`, `new_host`, `personal_data_sent`, `marked_not_personal`,
  `behaviour_changed`), a `detail` and a `why`.
- **`POST releases` and `POST decode-failures` answer 202,** and the others 200.

| Failure | Status | When |
|---|---|---|
| `package_not_found`, `release_not_found`, `archive_not_found`, `release_request_not_found` | 404 | There is no such thing |
| `not_in_log` | 404 | The digest isn't in the log, or was logged after the size asked about |
| `size_past_head` | 422 | A size is past the head, or the sizes are the wrong way round |
| `repository_refused` | 422 | It isn't a repository reached over HTTPS, or another publisher releases from it |

A release refused for its publisher is `failed`, with a bar row whose `check`
is `publisher` and whose `detail` says why. `jadpo package publish` shows it as
`publish.publisher_mismatch`.

#### The log

The log is an append-only Merkle tree, hashed as RFC 6962 does with SHA-256.
Each leaf is one line, `@acme/postcodes 2.1.0 sha256:…`, so a digest can't
stand for another package's release.

`add` and `update` keep the last head they saw in `.jadpo/registry_head`. They
ask `log/consistency` to prove that the new head extends it, then `log/proof`
to prove that the release is in the log, and refuse if either fails. Proofs are
made by RFC 6962 and checked by RFC 9162. The root is never sent with a proof,
since the client checks against the head it holds.

A head can be signed. In `GET log/signed-head`, `signature` is an Ed25519
signature over the line `jadpo-log-head {size} {root}`, its root as 64 hex
digits, written as a `Bytes` is. `key` is the `PublicKey` that checks it. A
registry signs with [`crypto.sign`](19-standard-library.md#signatures) and can
change its keys. When `jadpo` holds a key for the registry it asks, it uses
this request in place of `log/head`, and refuses a head with no signature, a
wrong one, or a key it doesn't hold (`install.not_proved`).
`JADPO_REGISTRY_KEY` gives the keys of a stand-in registry, separated by
commas.

The lock records the registry's name for a package: `package Postcodes.v2
version 2.1.0 registry @acme/postcodes digest sha256:…`.

#### Finding copies of a published function

`jadpo suggest` uses `POST fingerprints/query` to find your app's copy of a
published function ([Functions that already
exist](14-tooling.md#functions-that-already-exist)). It sends only prefixes,
five lower-case hex digits each and at most 1,000 a request. The registry
answers with everything that starts with each one, so it never learns which
function your app has. A prefix of another length, or more than 1,000, is 422
`invalid_input`. The fingerprints are the `source` ones `jadpo package verify`
writes for each release.

#### Reporting an answer that can't be decoded

`POST decode-failures` holds a shape and never a value. `shape` is a list of at
most 1,000 members. Each has a `path` from the answer's root of at most 256
bytes, `$.data[].id`, and a `kind`: `object`, `list`, `text`, `number`, `bool`
or `null`.

A member's name is sent only when it starts with a letter and is letters, `_`
and `-`, at most 64 bytes. Any other is `*`, such as a customer's ID used as a
key, so a value can't leave as a name. Anything else is 422 `invalid_input`.

#### Checking a registry against this page

`jadpo package protocol <document>` checks a registry's OpenAPI document
against the table above ([Tooling](14-tooling.md#jadpo-package-protocol)).
Every row must be served below `/registry/v1/`, with its placeholders, query,
body, status, answer and failures, and with no sign-in. Nothing else may be,
except `openapi.json`. What a Jadpo application adds by itself is ignored: the
runtime's shared failures, `x-jadpo-` keywords and an `Idempotency-Key` header.

## The verifier
<!-- topic: the-verifier -->

The verifier compiles a package and runs its tests before the registry takes
it. You can run the same check on your own machine: `jadpo package verify
<folder> --previous <folder> --json`. The rest of this topic is about running
it as a service.

`verify` runs [what publishing requires](#what-publishing-requires) and writes
everything a release shows: the bar's rows, surface, facts, change record,
fingerprints, and the Jadpo release it was checked with. `--publisher <handle>`
says who the release is for, and the `publisher` row fails when `package.jadpo`
names anyone else.

A package's tests are code from anyone, so the verifier limits where that code
runs and what can come back from it.

### The service

`--serve` answers the registry over HTTPS, with a credential the registry
holds. Each request names a repository, a commit and the previous release's
digest. A verification takes longer than a call may, so the registry starts one
and asks after it.

It comes as a container image, published with each Jadpo release and
pre-release under its version. The newest pre-release is also tagged
`pre-release`.

| Request | Answers |
|---|---|
| `GET /health` | `{ "status": "ok" }`, the only answer with no credential |
| `POST /v1/resolve` | Given `repository` and `tag`, the `commit` it points at, for a tag being published and to tell when one moved |
| `POST /v1/verifications` | Given `repository`, `commit`, `previous_digest` (`null` for a first release) and `publisher` (the handle it is being released for; absent or `null` when that isn't known), starts one and answers 202 with its `id`. The same four name the same one |
| `GET /v1/verifications/{id}` | Its `state` (`verifying`, `checked`, `could_not_check`), its `result` once checked and its `failure`'s `code` and `message` if it couldn't be |
| `GET /v1/verifications/{id}/source` | For a release that passed, what a model reads to write [its account](#what-a-release-shows): `files`, each with its `path` and `text`, and `truncated` |
| `GET /v1/verifications/{id}/diff` | For a release that passed, what a model reads for what the facts can't show: `diff`, as `git diff` writes it against the previous release, `null` for a first release, and `truncated` |

### What it answers

`result` has every field, `null` or empty where it has no value:

| Field | Holds |
|---|---|
| `passed`, `package`, `version`, `bar`, `problems` | Whether it passed, and each check |
| `surface`, `facts`, `change_record`, `previous` | What [a release shows](#what-a-release-shows) |
| `descriptions` | The package's description as `package`, and each public declaration's under `declarations`, with its `name` and `description`. `null` until the package compiles |
| `fingerprints` | Those of every public function and declaration |
| `fixes` | What [`jadpo fix`](14-tooling.md#jadpo-fix) would change. Each has its `declaration`, `rule`, `path`, `line`, `standard`, the `fixes` it takes (`swap`, `rename`) and `swap`, the files a swap changes as `jadpo fix --json` lists them, or `null` when it can't be swapped cleanly |
| `conformance` | For each capability the package fills ([Proving a package works](#proving-a-package-works)): `capability`, `conforms`, `against` (`recordings`), `cases` (each `case`, `state` and `detail`), the `problem` that stopped it, and `digest` for a release that passed |
| `jadpo`, `checked_with` | The Jadpo releases it was checked with |
| `left_out` | Files the commit has and the release doesn't |
| `digest`, `archive` | For a release that passed. The archive is the tar file of [`GET archives/{digest}`](#the-registry-protocol), in Base64 |

A release whose whole answer is over 10 MiB fails. The source and the diff are
asked for separately, each at most 8 MiB, past which `truncated` says some was
left out. The package's author wrote them, so a model must read them as data.

`could_not_check` says nothing about the release, and can be asked for again.
Its codes are `repository_refused`, `commit_not_fetched`, `previous_not_found`,
`previous_digest_mismatch` and `verifier_failed`. The service's other failures,
in the [failure envelope](07-http.md):

| Status | Codes |
|---|---|
| 401 | `unauthorized` |
| 404 | `tag_not_found`, `verification_not_found` |
| 422 | `repository_refused`, `commit_refused`, `tag_refused`, `digest_refused`, `publisher_refused`, `invalid_body` |
| 502 | `repository_unreachable` |
| 503 | `verifier_busy`, when 16 are waiting |

### What a commit may hold

The files are listed and checked before any of them is written anywhere. A
release may hold only text:

- `.jadpo` source and `.jadpo_record` records;
- `GUIDE.md` and `CHANGELOG.md` at its root;
- `.json` files under a `recordings/` folder;
- a `jadpo.lock` in a folder such as `sample/`.

Together they come to at most 7 MB and 10,000 files
([`publish.too_large`](../errors/publish.too_large.md)). Any other file, a
symbolic link or a submodule refuses the commit
([`publish.file_not_allowed`](../errors/publish.file_not_allowed.md)).

Files a repository needs for itself are left out of the archive and the digest,
and `left_out` lists them: hidden files and folders, and a root `README`,
`LICENSE`, `LICENCE`, `COPYING` or `NOTICE`. `jadpo package verify <folder>`
has the same `files` row.

### Where a package's code runs

Each run is in a sandbox of its own, which shares nothing with another:

| | |
|---|---|
| Network | None: a network namespace of its own |
| The machine | Nothing but the system's programs, read-only, and the release's folders, read-only |
| Its own files | A temporary folder of at most 512 MB, in memory, gone when it ends |
| The verifier | None of its variables, the credential included, and no sight of its process |
| Limits | 300 seconds of CPU, 600 seconds, 3 GB of memory, 256 MB in one file, 4,096 processes, 1,024 open files, 32 MB of output |

One verification runs at a time. A run stopped at a limit fails the release
with the bar's `limits` row.

**A package can't fake its result.** `jadpo package verify` runs twice. The
first run, with `--no-run`, runs none of the package's code, and gives the
surface, facts, fingerprints, version and change record. The second runs the
examples, tests, recipes and decoders, and the previous release's. If the
second says anything different about what the first decided, the release fails
with the bar's `agreement` row.

### Reaching a repository

A repository is an `https://` address at a host name, on the default port, with
no credential. Every address the host has must be public, so this machine,
private networks and a cloud's metadata service are refused. `git` is given the
address that was checked, so a name that changes afterwards reaches nothing
else.

It follows no redirect: the old address of a renamed or moved repository is
`repository_refused`, since the registry checks who a version comes from by its
address. It runs no hook, filter or submodule, and reads the commit without
checking it out. A previous release comes from the registry's `GET
archives/{digest}`, and is used only once its digest matches.

### Which Jadpo it uses

It checks with the release its image carries, the newest once deployed. When
the package's `jadpo:` names another line, it also runs the bar with that
line's newest release, as the `declared jadpo` row and an entry in
`checked_with`. A release too old to have `verify` can't say, and the row says
so. What a release shows always comes from the newest.

### Running it

`jadpo package verify --serve [--listen <address>] [--registry <url>]` runs
only on Linux, with [bubblewrap](https://github.com/containers/bubblewrap). It
needs the credential in `JADPO_VERIFIER_TOKEN`, at least 32 characters. Before
it listens it confirms that a program in its sandbox has no network, and
otherwise stops with
[`cli.verifier_start_failed`](../errors/cli.verifier_start_failed.md).

It speaks HTTP on `127.0.0.1:8080` unless told otherwise, so put HTTPS in front
of it. `--registry` is where it fetches previous releases from,
`https://jadpo.dev/registry/v1/` by default.

jadpo.dev runs the image on Cloudflare Containers, behind a small Worker at
`verifier.jadpo.dev` that holds the credential and ends HTTPS. A verification
lives in the container's memory. The registry asks after a running one each
minute, which keeps the container awake until it ends, and keeps the result
itself.

## Connecting in `app.jadpo`
<!-- topic: connecting-in-app-jadpo -->

A connection is how your app reaches a database, a mail server or a provider's
API. You declare each one once, in `connections:` in `app.jadpo`.

Here is one connection to a provider's API, with everything it needs. The app
describes the API itself, in `shared/providers/`:

`app.jadpo`:

```jadpo check project=connecting-one file=app.jadpo
application {
    connections: {
        couriers: {
            package: AcmeCouriers.v1
            domains: [shipping]
            credential: config.couriers_api_key
            environment: config.couriers_environment
        }
    }
}
```

`config.jadpo`:

```jadpo check project=connecting-one file=config.jadpo
config {
    couriers_api_key: Text {
        secret: true
    }
    couriers_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
```

`shared/providers/acme_couriers/v1/package.jadpo`:

```jadpo check project=connecting-one file=shared/providers/acme_couriers/v1/package.jadpo
/// Acme Couriers' booking API, written from its documentation.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

`shared/providers/acme_couriers/v1/provider.jadpo`:

```jadpo check project=connecting-one file=shared/providers/acme_couriers/v1/provider.jadpo
/// Acme Couriers' booking API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    credential: CredentialScheme.bearer
}
```

`shared/providers/acme_couriers/v1/resources/bookings.jadpo`:

```jadpo check project=connecting-one file=shared/providers/acme_couriers/v1/resources/bookings.jadpo
public resource bookings {
    create: {
        method: HttpMethod.post
        path: "/v1/bookings"
        input: CreateBooking
        output: Booking
        changes: true
        idempotent: true
        source: PackageSource.written
    }
}
```

`shared/providers/acme_couriers/v1/types/create_booking.jadpo`:

```jadpo check project=connecting-one file=shared/providers/acme_couriers/v1/types/create_booking.jadpo
/// What booking a collection takes.
public type CreateBooking = Object {
    postcode: Text {
        personal: PersonalData.contact
    }
}
```

`shared/providers/acme_couriers/v1/types/booking.jadpo`:

```jadpo check project=connecting-one file=shared/providers/acme_couriers/v1/types/booking.jadpo
/// A booked collection.
public type Booking = Object {
    id: Text
}
```

An action in `shipping` can now call it:

`domains/shipping/actions/book.jadpo`:

```jadpo check project=connecting-one file=domains/shipping/actions/book.jadpo
use app { couriers }
use shared/providers/acme_couriers

/// Books a collection with the courier, through its connection.
action book(request: AcmeCouriers.CreateBooking) -> AcmeCouriers.Booking {
    return couriers.bookings.create(request)
}
```

| Line | What it does |
|---|---|
| `couriers: {` | Your name for the connection |
| `package: AcmeCouriers.v1` | The package, by name and version |
| `domains: [shipping]` | The domains whose actions may call it |
| `credential: config.couriers_api_key` | The secret, from a setting |
| `environment: config.couriers_environment` | Which of the package's hosts to use |
| `return couriers.bookings.create(request)` | The call, through the connection |

### The keys

This block uses more of the keys. `Stripe` and `ExchangeRates` stand for
packages an app has installed:

```jadpo fragment
// app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        stripe: {
            package: Stripe.v2024_06_20
            domains: [payments]
            credential: config.stripe_secret_key
            environment: config.stripe_environment
            webhooks: {
                secret: config.stripe_webhook_secret
            }
            erasure: {
                key: User.stripe_customer_id
            }
            development: {
                sandbox: [payment_intents.retrieve, customers]
            }
        }
        couriers: {
            package: AcmeCouriers.v1
            domains: [shipping]
            credential: config.couriers_api_key
            environment: config.couriers_environment
            timeout: 5s
        }
        rates: {
            package: ExchangeRates.v1
            domains: [finance]
            credential: config.rates_key
            polls: {
                latest: 6h
            }
        }
    }
}
```

| Key | What it does |
|---|---|
| `driver:` or `package:` | A driver built into Jadpo, or a package by its name and version |
| `domains:` | The domains whose actions may call the connection. No other domain can |
| `credential:` | A `secret: true` setting ([Secrets](10-configuration-and-time.md#secrets)). The package says how it is sent, and your code can never read it. For a provider that acts for each user, it is an `OAuthGrant` ([OAuth grants](#oauth-grants)) |
| `environment:` | A `ProviderEnvironment` setting, `.sandbox` or `.live`, which picks between the package's hosts |
| `host:` | The address, for a package with no fixed host: another Jadpo app, a self-hosted product, or a service already running elsewhere |
| `timeout:`, `retry:` | Change the default [time limit and retries](#time-limits-and-retries) |
| `max_concurrent:` | Lowers the package's limit on calls at once |
| `webhooks:` | The webhook secret and, for webhooks that need a reply, `replies:` ([Receiving from outside](#receiving-from-outside)) |
| `polls:` | Changes how often a [poll](#polls) runs |
| `erasure:` | The field that holds a person's key at this provider ([Erasing a person at a provider](#erasing-a-person-at-a-provider)) |
| `development:` | What reaches the sandbox in `jadpo dev` ([Provider calls in development](#provider-calls-in-development)) |
| `outbound:` | The hosts a [service run by Jadpo](#running-a-service-in-a-container) may reach |
| A package's own settings | By name, such as `message_stream: "outbound"` |

Calls are HTTPS only, and Jadpo never follows a redirect or uses a proxy.

To use two versions of one package, declare two connections. A library package
needs none.

### A host from a setting, and a package's own settings

Here `couriers` goes to a fixed host. The `ledger` package has no fixed host,
so its connection gives the address, and a setting the package asks for:

```jadpo check project=p71c-connect file=app.jadpo
application {
    connections: {
        couriers: {
            package: AcmeCouriers.v1
            domains: [shipping]
            credential: config.couriers_api_key
            environment: config.couriers_environment
            timeout: 5s
        }
        ledger: {
            package: Ledger.v1
            domains: [billing]
            credential: config.ledger_token
            host: config.ledger_address
            account: "shop"
        }
    }
}
```

```jadpo check project=p71c-connect file=config.jadpo
config {
    couriers_api_key: Text {
        secret: true
    }
    couriers_environment: ProviderEnvironment
    ledger_address: Url
    ledger_token: Text {
        secret: true
    }
}
```

```jadpo check project=p71c-connect file=shared/providers/acme_couriers/v1/package.jadpo hidden
/// Acme Couriers' booking API, written from its documentation.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p71c-connect file=shared/providers/acme_couriers/v1/provider.jadpo hidden
/// Acme Couriers' booking and tracking API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=p71c-connect file=shared/providers/acme_couriers/v1/resources/bookings.jadpo hidden
public resource bookings {
    create: {
        method: HttpMethod.post
        path: "/v1/bookings"
        input: CreateBooking
        output: Booking
        changes: true
        idempotent: true
        source: PackageSource.written
    }
}
```

```jadpo check project=p71c-connect file=shared/providers/acme_couriers/v1/types/create_booking.jadpo hidden
/// What booking a collection takes.
public type CreateBooking = Object {
    postcode: Text {
        personal: PersonalData.contact
    }
    slot: Text {
        personal: none
    }
}
```

```jadpo check project=p71c-connect file=shared/providers/acme_couriers/v1/types/booking.jadpo hidden
/// A booked collection.
public type Booking = Object {
    id: Text
}
```

```jadpo check project=p71c-connect file=shared/providers/ledger/v1/package.jadpo hidden
/// The shop's ledger service, run by its finance team.
package Ledger.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p71c-connect file=shared/providers/ledger/v1/provider.jadpo
/// The ledger's API, at the address each deployment gives.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    settings: {
        account: Text
    }
}
```

```jadpo check project=p71c-connect file=shared/providers/ledger/v1/resources/postings.jadpo hidden
public resource postings {
    create: {
        method: HttpMethod.post
        path: "/v1/postings"
        input: NewPosting
        output: Posting
        changes: true
        idempotent: false
        source: PackageSource.written
    }
}
```

```jadpo check project=p71c-connect file=shared/providers/ledger/v1/types/new_posting.jadpo hidden
/// An amount to record.
public type NewPosting = Object {
    reference: Text {
        personal: none
    }
    pence: Int {
        personal: none
    }
}
```

```jadpo check project=p71c-connect file=shared/providers/ledger/v1/types/posting.jadpo hidden
/// A recorded amount.
public type Posting = Object {
    id: Text
}
```

```jadpo check project=p71c-connect file=domains/shipping/types/parcel_reference.jadpo hidden
/// A courier's reference for a parcel.
type ParcelReference = Text {
    max_length: 40
}
```

```jadpo check project=p71c-connect file=domains/shipping/actions/read_reference.jadpo hidden
use shipping/types { ParcelReference }

/// Reads a parcel's reference.
action read_reference(reference: ParcelReference) -> ParcelReference {
    return reference
}
```

```jadpo check project=p71c-connect file=domains/billing/types/invoice_code.jadpo hidden
/// The code an invoice is filed under.
type InvoiceCode = Text {
    max_length: 20
}
```

```jadpo check project=p71c-connect file=domains/billing/actions/file_invoice.jadpo hidden
use billing/types { InvoiceCode }

/// Files an invoice under its code.
action file_invoice(code: InvoiceCode) -> InvoiceCode {
    return code
}
```

| Line | What it does |
|---|---|
| `host: config.ledger_address` | The address, from a `Url` setting |
| `account: "shop"` | The package's own setting |
| `settings: {` | In `provider.jadpo`: the settings every connection gives |

A package's setting is a `Text`, an `Int`, a `Decimal`, a `Bool` or a
`Duration`. Every connection gives each one, written out or read from a setting
of that type (`account: config.ledger_account`), unless it has a `default:`
(`account: Text { default: "shop" }`).

### Naming a connection

A connection can't have the name of one of the app's domains or libraries, so
`billing.<name>` always means one thing. The error is at the connection,
because that is the name you can change without moving code:

```jadpo check project=p71c2-clash file=config.jadpo hidden
config {
    database_url: PostgresUrl
}
```

```jadpo check project=p71c2-clash file=domains/billing/types/invoice_code.jadpo hidden
/// The code an invoice is filed under.
type InvoiceCode = Text {
    max_length: 20
}
```

```jadpo check project=p71c2-clash file=domains/billing/actions/file_invoice.jadpo hidden
use billing/types { InvoiceCode }

/// Files an invoice under its code.
action file_invoice(code: InvoiceCode) -> InvoiceCode {
    return code
}
```

```jadpo check project=p71c2-clash file=app.jadpo expect=semantic.duplicate_declaration
application {
    connections: {
        billing: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
}
```

```text output
error: Connection `billing` is named like domain `billing`
 --> app.jadpo:3:9
  |
3 |         billing: {
  |         ^^^^^^^ already a domain
  reason: Connections share one namespace with domains and libraries, so `billing.<name>` means one thing; it is already the domain `billing`.
  next: Rename the connection, such as `billing_api`, and the calls through it (agent)
  rule: semantic.duplicate_declaration
  help: https://jadpo.dev/docs/errors/semantic.duplicate_declaration

check failed: 1 error, 4 files
```

### The network report

The network report lists every host your app can reach, so a reviewer sees a
new one before it ships. `jadpo check` writes it to `build/report/network.md`,
with a `.json` twin. For the app above:

| Connection | Host | When | For | Domains |
|---|---|---|---|---|
| `couriers` | `https://api.acme-couriers.example` | `config.couriers_environment` is `live` | `AcmeCouriers.v1` | `shipping` |
| `couriers` | `https://sandbox.acme-couriers.example` | `config.couriers_environment` is `sandbox` | `AcmeCouriers.v1` | `shipping` |
| `ledger` | the address in `config.ledger_address` | always | `Ledger.v1` | `billing` |

**A new host needs a person's acceptance.** `jadpo check` also keeps the hosts
in `network.jadpo_record` at the root. A host the default branch doesn't have,
a new connection's included, needs `couriers: NetworkChange.host_added`
([Acceptances](18-records-and-manifest.md#acceptances)).

As in [the permissions report](09-policy.md#the-permissions-report), rows are
in order, here of connection and host, with no times or totals. So a new host
is a one-line change in review. Some rows are special:

- **A database or a cache** is listed at the address in its `url:` setting, for
  the domains whose entities it stores. `For` says `without TLS` when the
  connection says `tls: false`, and names the `authority:` setting if there is
  one ([PostgreSQL over TLS](05-data.md#postgresql-over-tls)).
- **A service Jadpo runs** is listed by its image. Each host its connection's
  `outbound:` grants is a row of its own, for `` `Gotenberg.v9`'s service ``.
- **Outgoing webhooks** are one row, `outgoing_webhooks`, with the entity whose
  records register the addresses, for the domains whose events are sent
  ([Outgoing webhooks](16-built-in-services.md#outgoing-webhooks)).
- **A Matter connection** that makes Jadpo a border router has a row for its
  Thread network ([Jadpo as a border router](#jadpo-as-a-border-router)).
- **A store of files on the disk** reaches no host, so it isn't listed.

## Calling
<!-- topic: calling -->

You call a provider's API through a connection ([Connecting in
`app.jadpo`](#connecting-in-appjadpo)), and a library package's functions by
the package's name ([Kinds of package](#kinds-of-package)).

### Calling a provider

You write a call as `connection.resource.operation(input)`. This sketch books a
collection for a stored `Shipment`, and saves the booking's ID on it:

```jadpo fragment
// domains/shipping/actions/book_collection.jadpo
action book_collection(shipment: Shipment) fails CollectionSlotGone -> Shipment {
    var request: AcmeCouriers.CreateBooking = AcmeCouriers.CreateBooking {
        postcode: shipment.postcode
        slot_id: shipment.slot
    }
    var booking: AcmeCouriers.Booking = attempt couriers.bookings.create(request) {
        slot_taken: CollectionSlotGone
    }
    return attempt Shipment.update(shipment) {
        set: {
            booking_id: booking.id
        }
    }
}
```

| Line | What it does |
|---|---|
| `var request: AcmeCouriers.CreateBooking = AcmeCouriers.CreateBooking {` | Builds the package's own input type |
| `var booking: AcmeCouriers.Booking = attempt couriers.bookings.create(request) {` | Makes the call. `attempt` is there because it can fail ([Passing a failure on: `attempt`](04-failures.md#passing-a-failure-on-attempt)) |
| `slot_taken: CollectionSlotGone` | Turns the package's failure `slot_taken` into the app's own ([Turning one failure into another](04-failures.md#turning-one-failure-into-another)) |
| `return attempt Shipment.update(shipment) {` | Saves the booking, after the call |

The file brings the connection in with `use app { couriers }`. A package's
public action is called the same way, as `connection.action(input)`. Only
[actions](03-logic.md#functions-and-actions) may call either, not functions. [A
call, step by step](#a-call-step-by-step) has a complete example.

### Calling a library package

You call a library package's functions by the package's name, with no connection:

```jadpo fragment
// domains/accounts/actions/save_address.jadpo
use packages/postcodes

var postcode: Postcodes.UkPostcode = attempt Postcodes.uk.parse(input.postcode) {
    invalid_postcode: AddressInvalid
}
```

### Types

The types come from the package. The compiler checks what you send. While
running, a response is checked only for the fields your code reads, so a
provider that adds or changes other fields breaks nothing.

An operation takes the package's own types and the built-in ones. Passing your
app's own object is `type.mismatch`.

#### Values of any shape: `AnyObject`

Some providers take values whose shape is up to you, such as Postmark's
template variables and Stripe's metadata. The package declares such a field as
`AnyObject` ([Other built-in
types](02-values-and-types.md#other-built-in-types)), and you give it any of
your own object types:

```jadpo check project=any-object file=app.jadpo hidden
application {
    connections: {
        postmark: {
            package: Postmark.v1
            domains: [accounts]
            credential: config.postmark_token
            environment: config.postmark_environment
        }
    }
}
```

```jadpo check project=any-object file=config.jadpo hidden
config {
    postmark_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
    postmark_token: Text {
        secret: true
    }
}
```

```jadpo check project=any-object file=shared/providers/postmark/v1/package.jadpo hidden
/// Postmark's email API.
package Postmark.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=any-object file=shared/providers/postmark/v1/provider.jadpo hidden
/// How Postmark is reached.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.postmarkapp.com"
        sandbox: "https://api.postmarkapp.com"
    }
    credential: CredentialScheme.header
    credential_header: "X-Postmark-Server-Token"
}
```

```jadpo check project=any-object file=shared/providers/postmark/v1/types/message_sent.jadpo hidden
/// The email Postmark accepted.
public type MessageSent = Object {
    message_id: Text {
        wire_name: "MessageID"
    }
}
```

```jadpo check project=any-object file=shared/providers/postmark/v1/resources/email.jadpo hidden
public resource email {
    send_with_template: {
        method: HttpMethod.post
        path: "/email/withTemplate"
        input: TemplatedEmail
        output: MessageSent
        changes: false
        source: PackageSource.written
    }
}
```

`shared/providers/postmark/v1/types/templated_email.jadpo`:

```jadpo check project=any-object file=shared/providers/postmark/v1/types/templated_email.jadpo
/// An email made from one of the server's templates.
public type TemplatedEmail = Object {
    from: Email {
        wire_name: "From"
    }
    to: Email {
        wire_name: "To"
    }
    template_alias: Text {
        wire_name: "TemplateAlias"
        personal: none
    }
    /// What the template's placeholders read.
    template_model: AnyObject {
        wire_name: "TemplateModel"
        personal: PersonalData.identifying
    }
}
```

```jadpo check project=any-object file=domains/accounts/types/customer_name.jadpo hidden
/// A customer's name as they gave it.
type CustomerName = Text {
    min_length: 1
    max_length: 100
}
```

`domains/accounts/types/welcome_model.jadpo`:

```jadpo check project=any-object file=domains/accounts/types/welcome_model.jadpo
use accounts/types { CustomerName }

/// What the welcome template reads.
type WelcomeModel = Object {
    name: CustomerName
    product_name: Text
}
```

`domains/accounts/actions/send_welcome.jadpo`:

```jadpo check project=any-object file=domains/accounts/actions/send_welcome.jadpo
use app { postmark }
use accounts/types { CustomerName, WelcomeModel }
use shared/providers/postmark

/// Welcomes a new customer.
action send_welcome(to: Email, name: CustomerName) -> Postmark.MessageSent {
    var email: Postmark.TemplatedEmail = Postmark.TemplatedEmail {
        from: "hello@shop.example"
        to: to
        template_alias: "welcome"
        template_model: WelcomeModel {
            name: name
            product_name: "Shop"
        }
    }
    return postmark.email.send_with_template(email)
}
```

```jadpo check project=any-object file=domains/accounts/actions/send_welcome.test.jadpo
use app { postmark }
use shared/providers/postmark

test "the welcome goes out with its model" {
    fakes: {
        postmark.email.send_with_template: [
            Postmark.MessageSent {
                message_id: "m_1"
            }
        ]
    }
    var sent: Postmark.MessageSent = send_welcome("ada@example.test", "Ada")
    assert sent.message_id == "m_1"
}
```

Postmark is sent `"TemplateModel": {"name": "Ada", "product_name": "Shop"}`. A
field that is `none` is left out.

- **It must be an object type.** Text or a list there is `type.mismatch`.
- **What it holds is checked where you give it.** A `File` or a `FileContents`
  in it is sent as described below, and a `Password` is
  [`type.password_sent_to_provider`](../errors/type.password_sent_to_provider.md).
- **It goes only one way.** A package may write `AnyObject` or `AnyObject?`
  only as a field of an object type that an operation's `input:` takes.
  Anywhere else, such as an `output:`, an event, a webhook's `reply:` or your
  app's own types, it is
  [`type.any_object_outside_input`](../errors/type.any_object_outside_input.md),
  because its JSON couldn't be read back.

#### Files and secrets

- **A `File` is sent as its bytes,** in Base64, from an operation's `input:` or
  a webhook's `reply:`. The store and the key never leave your app ([What a
  `File` holds](16-built-in-services.md#what-a-file-holds)). It is read as the
  call is made, or once the reply's action has committed. One over 10 MB, or
  whose bytes are gone, is a fault, and nothing is sent.
- **A `FileContents`,** which `store.read` gives, is sent from an `input:` as
  its Base64 ([`store.read(file)`](16-built-in-services.md#storereadfile)).
- **Neither can come back.** In an `output:`, a `wire_output:` or a webhook's
  event, either is `type.batch_input`, since a provider could name any file.
- **A secret** you give an operation is sent as it is. A `Password` needs a
  person's sign-off at the call, and a webhook's `reply:` can't hold a secret
  ([Sending a password to a
  provider](19-standard-library.md#sending-a-password-to-a-provider)).

### Failures

Map a package's failure to one of your app's own at the call. One you don't map
becomes a [fault](04-failures.md#faults): an unexpected error, which never
appears in your `fails` list.

Any outside call can also fail in these ways, whatever the package declares:

| Failure | When |
|---|---|
| `misconfigured` | The provider rejected the credential |
| `unavailable` | The provider surely did nothing |
| `outcome_unknown` | The provider may have acted |
| `timed_out` | No answer came in time. You can map it to an `unavailable` failure of your own, only where the operation is safe to send again ([Retrying a call, and timing out](#retrying-a-call-and-timing-out)) |

### Idempotency keys

An idempotency key lets a provider recognise a request sent twice, and act on
it once. Jadpo makes and sends it: you never choose one. The package says where
it goes.

The key comes from what identifies this piece of work:

- in a route, the client's `Idempotency-Key` header or the request's ID
  ([Idempotent writes](07-http.md#idempotent-writes));
- in a subscriber or a schedule, the delivery being handled ([Delivery: at
  least once, safe to
  repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)).

Jadpo never sends that value itself. It hashes it with the application, the
environment, the connection, who is calling, the call's step number and a key
generation. So two callers who send the same `Idempotency-Key` never get each
other's result from a provider. What is sent is `jd1_` and 32 characters, cut
to the package's `max_length:` where the provider takes fewer.

### Time limits and retries

By default a call may take 3 seconds, and is tried up to 3 times within 30
seconds. You change these with `timeout:` and `retry: { attempts: within: }` on
the connection.

Only a call that is safe to repeat is tried again: the request never left, the
provider said it did nothing, or the operation is idempotent.

A route has 10 seconds unless its `deadline:` says otherwise ([Time
limits](07-http.md#time-limits)). Three tries fit within that, so a route that
makes one call needs no `deadline:`. Retrying never runs past the route's
deadline. In background work it stops at `within:`, or when the work's own time
runs out.

`max_concurrent:` limits how many calls run at once in each copy of the app.
Others wait, and a waiting subscriber's delivery is tried again later ([How
polls and `max_concurrent:` run](#how-polls-and-max_concurrent-run)). A
package's rate limits space calls out before the provider refuses them. Do
heavy work, such as making PDFs, in a subscriber and not in a route.

### Pages of results

A list operation gives a `Page<T>` ([Pages](06-reads-and-writes.md#pages)),
with its `items` and the cursor for the `next` page. To ask for that page, send
`page.next` in the input's `PageCursor` field.

To go through a whole list, use one of these in the background:

- **`batches.each(from:, each:, finished:, key:)`** runs an action for each
  item, and carries on where it stopped ([Walking records or a provider's
  list](12-jobs-and-events.md#walking-records-or-a-providers-list-batcheseach)).
- **A file helper's write,** such as `json_lines.write`, takes the same `from:`
  and writes every page into a file ([Data
  formats](19-standard-library.md#reading-and-writing-a-files-rows)).

If the `each:` action makes outside calls itself, items are taken one at a
time, and the item's type needs an `id` field with the provider's ID ([Items
that make outside calls](12-jobs-and-events.md#items-that-make-outside-calls)).

Take care where a provider pages by offset and not by a cursor. If each item
leaves the list as you deal with it, later items move onto pages already read,
and the walk passes them over.

### Calls and writes

In an action, make your calls first and your writes after. The writes are saved
together once the last call returns, so no transaction is open during a call.
If saving fails, the action runs again, and its calls are repeated with the
same keys. If a record you loaded before the call has changed since, the write
notices ([Outside calls hold no
transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).

- A call that changes something and takes no key must be the only changing call
  in its action. Several calls with keys follow [Several changing calls through
  a package](#several-changing-calls-through-a-package).
- For work that must follow a write, emit an event ([Emitting an
  event](12-jobs-and-events.md#emitting-an-event)).

### A call, step by step

Here the whole action books a collection:

```jadpo check project=p72c-call file=domains/shipping/actions/book_collection.jadpo
use app { couriers }
use shipping/failures { CollectionSlotGone }
use shared/providers/acme_couriers

/// Books a collection, mapping a slot the courier has given away to the
/// shop's own failure.
action book_collection(
    postcode: AcmeCouriers.Postcode,
    slot: AcmeCouriers.SlotId
) fails CollectionSlotGone -> AcmeCouriers.Booking {
    var request: AcmeCouriers.CreateBooking = AcmeCouriers.CreateBooking {
        postcode: postcode
        slot_id: slot
    }
    return attempt couriers.bookings.create(request) {
        slot_taken: CollectionSlotGone
    }
}
```

```jadpo check project=p72c-call file=domains/shipping/failures/collection_slot_gone.jadpo hidden
type CollectionSlotGone = Failure {
    kind: FailureKind.conflict
    message: "That collection slot has gone."
}
```

```jadpo check project=p72c-call file=app.jadpo hidden
application {
    connections: {
        couriers: {
            package: AcmeCouriers.v1
            domains: [shipping]
            credential: config.couriers_api_key
            environment: config.couriers_environment
            timeout: 5s
        }
    }
}
```

```jadpo check project=p72c-call file=config.jadpo hidden
config {
    couriers_api_key: Text {
        secret: true
    }
    couriers_environment: ProviderEnvironment
}
```

```jadpo check project=p72c-call file=shared/providers/acme_couriers/v1/package.jadpo hidden
/// Acme Couriers' booking API, written from its documentation.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p72c-call file=shared/providers/acme_couriers/v1/provider.jadpo hidden
/// Acme Couriers' booking and tracking API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    credential: CredentialScheme.bearer
    idempotency: {
        header: "Idempotency-Key"
        window: 24h
        max_length: 255
    }
    error_code: "error.code"
}
```

```jadpo check project=p72c-call file=shared/providers/acme_couriers/v1/types/create_booking.jadpo hidden
/// What booking a collection takes.
public type CreateBooking = Object {
    postcode: Postcode {
        personal: PersonalData.contact
    }
    slot_id: SlotId {
        wire_name: "slotId"
        personal: none
    }
}
```

```jadpo check project=p72c-call file=shared/providers/acme_couriers/v1/types/postcode.jadpo hidden
/// A postcode as the courier takes it.
public type Postcode = Text {
    max_length: 10
}
```

```jadpo check project=p72c-call file=shared/providers/acme_couriers/v1/types/slot_id.jadpo hidden
/// A collection slot's code.
public type SlotId = Text {
    max_length: 10
}
```

```jadpo check project=p72c-call file=shared/providers/acme_couriers/v1/failures/slot_taken.jadpo hidden
/// The slot was taken before the booking reached the courier.
public type SlotTaken = Failure {
    kind: FailureKind.conflict
    message: "The collection slot is no longer available."
}
```

- **The arm `slot_taken: CollectionSlotGone`** names the code of one of the
  operation's `failures:` and the app's failure of the same kind, here
  `conflict`. The provider's failure is kept as the cause, for the logs. A
  `match` on the call can handle the package's failures by name instead.
- **`misconfigured`** also covers an address Jadpo won't send to.
- **`unavailable`** means that the call can safely be made again. The provider
  answered `408` or `429`, or said the key is still in use, or the call never
  left. A call with a key that may have acted is `unavailable` too, since
  sending it again under the same key is safe.
- **`outcome_unknown`** means that a call with no key may have acted: the
  provider answered with a server error, or not in time.
- **A call after a write** is refused by `jadpo check`
  (`data.write_before_call`). If one were ever reached, it would be the fault
  `call_in_transaction`, and never sent.
- **If a record changes while the call is out,** the action runs again and
  repeats the call under its key.
- **In a batch,** an item whose `each:` action calls a provider is a batch of
  its own ([How a run is kept](12-jobs-and-events.md#how-a-run-is-kept)).

### Retrying a call, and timing out

Here the connection gives each try five seconds, and tries up to four times
within 20 seconds:

```jadpo check project=p72c2-retry file=app.jadpo
application {
    connections: {
        couriers: {
            package: AcmeCouriers.v1
            domains: [shipping]
            credential: config.couriers_api_key
            environment: config.couriers_environment
            timeout: 5s
            retry: {
                attempts: 4
                within: 20s
            }
        }
    }
}
```

Looking up a parcel changes nothing, so it is safe to repeat. If the courier
never answers in time, the action fails with the shop's own
`CourierUnavailable`:

```jadpo check project=p72c2-retry file=domains/shipping/actions/parcel_status.jadpo
use app { couriers }
use shipping/failures { CourierUnavailable }
use shared/providers/acme_couriers

/// Where a parcel is, or the shop's own failure when the courier doesn't
/// answer in time.
action parcel_status(
    parcel: AcmeCouriers.ParcelRef
) fails CourierUnavailable -> AcmeCouriers.Status {
    var tracked_parcel: AcmeCouriers.Parcel = attempt couriers.parcels.get(
        AcmeCouriers.ParcelLookup {
            id: parcel
        }
    ) {
        timed_out: CourierUnavailable
    }
    return tracked_parcel.status
}
```

```jadpo check project=p72c2-retry file=domains/shipping/failures/courier_unavailable.jadpo hidden
/// The courier isn't answering.
type CourierUnavailable = Failure {
    kind: FailureKind.unavailable
    message: "The courier isn't answering just now."
}
```

```jadpo check project=p72c2-retry file=config.jadpo hidden
config {
    couriers_api_key: Text {
        secret: true
    }
    couriers_environment: ProviderEnvironment
}
```

```jadpo check project=p72c2-retry file=shared/providers/acme_couriers/v1/package.jadpo hidden
/// Acme Couriers' tracking API.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p72c2-retry file=shared/providers/acme_couriers/v1/provider.jadpo hidden
/// Acme Couriers' tracking API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=p72c2-retry file=shared/providers/acme_couriers/v1/resources/parcels.jadpo hidden
public resource parcels {
    get: {
        method: HttpMethod.get
        path: "/v1/parcels/{id}"
        input: ParcelLookup
        output: Parcel
        changes: false
        source: PackageSource.written
    }
}
```

```jadpo check project=p72c2-retry file=shared/providers/acme_couriers/v1/types/parcel_lookup.jadpo hidden
/// Which parcel to look up.
public type ParcelLookup = Object {
    id: ParcelRef {
        personal: none
    }
}
```

```jadpo check project=p72c2-retry file=shared/providers/acme_couriers/v1/types/parcel_ref.jadpo hidden
/// The courier's reference for a parcel.
public type ParcelRef = Text {
    max_length: 40
}
```

```jadpo check project=p72c2-retry file=shared/providers/acme_couriers/v1/types/status.jadpo hidden
/// Where a parcel is, in the courier's words.
public type Status = Text {
    max_length: 40
}
```

```jadpo check project=p72c2-retry file=shared/providers/acme_couriers/v1/types/parcel.jadpo hidden
/// A parcel and where it is.
public type Parcel = Object {
    id: ParcelRef
    status: Status
}
```

**What is sent again:**

| What happened | Sent again |
|---|---|
| The call never left, or the provider said it did nothing (`408`, `429`, its key still in use) | Always |
| It may have acted (a server error, no answer in time), and it changes nothing or takes a key | Yes, unchanged, under the same key |
| It may have acted, changes something and takes no key | Never: it is `outcome_unknown` |

**How long it waits.** Up to 200 milliseconds before the second try, doubling
before each one after. Each wait is a random time up to that limit. If the
provider gives a `Retry-After` in seconds, Jadpo waits that long instead. A
wait that would end after `within:`, the route's deadline or the background
work's time ends the retrying, and the last answer stands. Each try is logged
as a call of its own.

**`timed_out:`** can be mapped only on an operation that changes nothing or is
`idempotent: true`, to a failure of kind `unavailable`. On any other it is
`failure.unknown_mapping`. It applies once every try has gone unanswered.

**A timeout you don't map** is `unavailable` where the call was safe to send
again, and `outcome_unknown` where it wasn't.

## Decoding
<!-- topic: decoding -->

Providers write values in many ways: a date as a number of seconds, a number as
text, money as a whole number of pence. A package says how each value is
written, and Jadpo turns it into the right type. Your code only ever sees an
`Instant`, a `Decimal` or `Money`.

You say it on a field, or on a whole operation:

```jadpo fragment
// packages/acme_couriers/v1/types/parcel.jadpo
public type Parcel = Object {
    collect_at: Instant {
        wire: Wire.unix_seconds
    }
    weight: Decimal {
        scale: 2
        wire: Wire.text
    }
    price: Money {
        wire: Wire.minor_units
        currency: Currency.gbp
    }
    slot: SlotWindow {
        decode: slots.parse_window
        encode: slots.format_window
    }
}

// packages/acme_couriers/v1/resources/tracking.jadpo
public resource tracking {
    get: {
        method: HttpMethod.get
        path: "/v1/parcels/{id}/tracking"
        input: TrackingLookup
        wire_output: TrackingTable
        output: List<TrackingEvent>
        decode: tables.to_events
        output_at: "data"
        failed_when: {
            path: "ok"
            equals: false
        }
        changes: false
        source: PackageSource.written
        docs: "https://docs.acme-couriers.example/api#tracking"
    }
}
```

| Written | On | Means |
|---|---|---|
| `wire: Wire.x` | A field | One of the [built-in encodings](#the-built-in-encodings-wire) |
| `wire_name:` | A field or an enum's variant | The provider's spelling of its name ([Spellings](#spellings-wire_name)) |
| `wire_parts:` | A field | The provider sends its parts separately, such as an amount and a currency ([Parts sent separately](#parts-sent-separately-wire_parts)) |
| `decode:` and `encode:` | A field | A pair of functions of the package's own, for anything else ([A field's own functions](#a-fields-own-functions-decode-and-encode)) |
| `wire_output:` and `decode:` | An operation | The answer as sent, and a function that turns it into `output:` ([A whole answer](#a-whole-answer-wire_output)) |
| `output: Bytes` | An operation | The answer's whole body is the value, such as a PDF ([An answer read whole](#an-answer-read-whole)) |
| `output_at:` | An operation | Where the real object is inside the answer |
| `failed_when:` | An operation | A `200` answer that is really a failure, by a path and the value that marks it. The failure's code is then read from `error_code:` ([A provider's failures](#a-providers-failures)) |

### Decoding or your own code?

Ask whether the conversion is needed to make the value mean what the provider's
documentation says it is.

- **Yes: the package decodes it.** Stripe's `amount: 1250, currency: "gbp"` is
  really money, and `"a,b,c"` is really a list.
- **No: your app's action does it.** Turning a correct value into the shape
  your app prefers is the app's own business.

The compiler can't tell the two apart, so the surface shows both the type as
sent and the type your code sees, for a reviewer to check.

### What to expect

- **A field with none of these** is written as Jadpo writes that type
  everywhere, so an amount is `{"amount": 1250, "currency": "GBP"}` and a
  quantity keeps its unit ([Standard library](19-standard-library.md)). Add
  `wire:` only where the provider differs.
- **A value that won't decode is a fault** naming the operation and the field.
  Contract runs against the sandbox find it before production does.
- **In your app's tests you script the clean type,** never the provider's form.
  The package's own tests and recordings cover its decoding.
- **Webhooks decode the same way.**
- **An importer can't see most of this,** so your agent adds it, and `jadpo
  package record` checks it against a real answer.
- **Jadpo itself reads and writes the bytes:** JSON, form-encoded, multipart,
  and XML for a reply ([Replies in XML](#replies-in-xml)). A package's
  functions only reshape values.

### An answer read whole

Some providers answer with a file itself, as Gotenberg answers with a PDF. Make
the operation's `output:` `Bytes`, or a type built on it:

```jadpo fragment
// packages/gotenberg/v9/resources/chromium.jadpo
public resource chromium {
    convert_html: {
        method: HttpMethod.post
        path: "/forms/chromium/convert/html"
        input: ConvertHtml
        output: Bytes
        changes: false
        failures: []
        source: PackageSource.written
    }
}
```

- **You get every byte as sent,** whatever the `Content-Type`. A refusal is
  read as any other ([A provider's failures](#a-providers-failures)).
- **Such an operation has no** `output_at:`, `failed_when:`, `wire_output:` or
  `decode:`, and its output is never `Bytes?`
  ([`package.operation_invalid`](../errors/package.operation_invalid.md)). If
  the provider sends JSON with the bytes inside, use an object type with a
  `Bytes` field.
- **At most 10 MB.** A longer answer is a fault naming the operation, and isn't
  asked for again.
- **It is kept as Base64** wherever an answer is kept: a step's record, the
  development call log, a recording. Your test scripts the `Bytes` value
  itself.

### Spellings: `wire_name:`

Where the provider spells a name differently, give its spelling with
`wire_name:`, on a field or an enum's variant:

```jadpo check project=p72c-call file=shared/providers/acme_couriers/v1/types/booking.jadpo
/// A booked collection.
public type Booking = Object {
    id: Text
    collect_at: Instant {
        wire_name: "collectAt"
    }
    part_of_day: SlotWindow {
        wire_name: "partOfDay"
    }
}
```

```jadpo check project=p72c-call file=shared/providers/acme_couriers/v1/types/slot_window.jadpo
/// When in the day a collection comes.
public type SlotWindow = Enum {
    morning
    after_noon: {
        wire_name: "after-noon"
    }
}
```

The operation says where the booking is in the answer, and what marks a failure:

```jadpo check project=p72c-call file=shared/providers/acme_couriers/v1/resources/bookings.jadpo
public resource bookings {
    create: {
        method: HttpMethod.post
        path: "/v1/bookings"
        input: CreateBooking
        output: Booking
        output_at: "data"
        failed_when: {
            path: "ok"
            equals: false
        }
        changes: true
        idempotent: true
        failures: [SlotTaken]
        source: PackageSource.written
    }
}
```

Then this answer is a `Booking` with `part_of_day: SlotWindow.after_noon`:
`{"ok": true, "data": {"id": "b-1", "collectAt": "2026-10-20T09:00:00Z",
"partOfDay": "after-noon"}}`.

And this one is the operation's `SlotTaken`, its code read from the package's
`error_code:`: `{"ok": false, "error": {"code": "slot_taken"}}`.

### The built-in encodings: `wire:`

There are sixteen:

| `wire:` | On a field of | The provider sends |
|---|---|---|
| `Wire.unix_seconds` | `Instant` | A number of seconds since 1970: `1792400400`, or `1792400400.25` with a fraction; written whole |
| `Wire.unix_milliseconds` | `Instant` | A whole number of milliseconds since 1970 |
| `Wire.iso_8601` | `Instant` | ISO 8601 text with any offset from UTC, `"2026-10-19T10:00:00+01:00"`; written in UTC |
| `Wire.day_month_year` | `CalendarDate` | `"19/10/2026"` |
| `Wire.hours_minutes` | `LocalTime` | `"07:30"`, a time to the minute |
| `Wire.seconds` | `Duration` | A number of seconds: `3600`, `1.5` |
| `Wire.milliseconds` | `Duration` | A whole number of milliseconds: `250` |
| `Wire.text` | `Int`, `Decimal` | The number as text: `"3"`, `"2.50"` |
| `Wire.number` | `Int`, `Decimal` | A JSON number, every place written kept: `2.50` |
| `Wire.number` or `Wire.text`, with `unit:` | A quantity | The number in the unit `unit:` names, as a JSON number or as text: `21.5` for `unit: TemperatureUnit.celsius` ([A quantity in a named unit](#a-quantity-in-a-named-unit-unit)) |
| `Wire.number` or `Wire.text` | `Money` whose type fixes its `currency:` | The amount in major units, as a JSON number or as text: `12.50`, `"12.50"` ([Money in major units](#money-in-major-units)) |
| `Wire.number` or `Wire.text` | `Bool` | `1` or `0`; `"true"` or `"false"` in any case, written in lower case |
| `Wire.percent` | `Percentage` | A JSON number of percent: `85` is 85% |
| `Wire.decimal_fraction` | `Percentage` | A JSON number of the fraction: `0.85` is 85% |
| `Wire.comma_separated` | A list of text, numbers or an enum's plain variants | One text, joined by commas: `"fragile,heavy"` |
| `Wire.base64` | `Text` | The Base64 of its UTF-8 |
| `Wire.json_text` | Anything | Its JSON, inside a string |
| `Wire.minor_units` | `Money` whose type fixes its `currency:` | A whole number of the currency's minor units: `1250` |
| `Wire.xml_text` | One value, in a reply its provider takes as XML | The value as its element's text rather than an attribute ([Replies in XML](#replies-in-xml)) |

Here a thermostat reports `{"ts": 1792400400.25, "temp_c": 21.5, "heating": 1,
"battery": 85}`:

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/types/room_reading.jadpo
/// What a thermostat reports about its room.
public type RoomReading = Object {
    taken_at: Instant {
        wire: Wire.unix_seconds
        wire_name: "ts"
    }
    temperature: RoomTemperature {
        wire: Wire.number
        unit: TemperatureUnit.celsius
        wire_name: "temp_c"
    }
    heating: Bool {
        wire: Wire.number
    }
    battery: BatteryLevel {
        wire: Wire.percent
    }
}
```

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/types/room_temperature.jadpo
/// A room's temperature, as far as a thermostat can read it.
public type RoomTemperature = Temperature {
    min: -20degC
    max: 50degC
}
```

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/types/battery_level.jadpo
/// How much charge a thermostat's battery has left.
public type BatteryLevel = Percentage {
    min: 0%
    max: 100%
}
```

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/recordings/rooms.latest.json
{
  "ts": 1792400400.25,
  "temp_c": 21.5,
  "heating": 1,
  "battery": 85
}
```

```jadpo check project=wr1-readings file=domains/home/actions/reading_of.jadpo hidden
use app { heating }
use shared/providers/acme_heating

/// What a room's thermostat last read.
action reading_of(room_name: AcmeHeating.RoomRef) -> AcmeHeating.RoomReading {
    return heating.rooms.latest(
        AcmeHeating.RoomLookup {
            room_name: room_name
        }
    )
}
```

```jadpo check project=wr1-readings file=domains/home/actions/reading_of.test.jadpo hidden
use app { heating }
use shared/providers/acme_heating

test "a reading comes back in its own units" {
    fakes: {
        heating.rooms.latest: [
            AcmeHeating.RoomReading {
                taken_at: "2026-10-19T09:00:00.250Z"
                temperature: 70.1degF
                heating: true
                battery: 85%
            }
        ]
    }
    var reading: AcmeHeating.RoomReading = reading_of("lounge")
    assert reading.temperature == 70.1degF
    assert reading.heating
    assert reading.battery == 85%
}
```

```jadpo check project=wr1-readings file=app.jadpo hidden
application {
    connections: {
        heating: {
            package: AcmeHeating.v1
            domains: [home]
            credential: config.heating_api_key
            environment: config.heating_environment
        }
    }
}
```

```jadpo check project=wr1-readings file=config.jadpo hidden
config {
    heating_api_key: Text {
        secret: true
    }
    heating_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
```

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/package.jadpo hidden
/// Acme Heating's thermostat API.
package AcmeHeating.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/provider.jadpo hidden
/// Acme Heating's thermostat API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-heating.example"
        sandbox: "https://sandbox.acme-heating.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/resources/rooms.jadpo hidden
public resource rooms {
    latest: {
        method: HttpMethod.get
        path: "/v1/rooms/{room_name}"
        input: RoomLookup
        output: RoomReading
        changes: false
        source: PackageSource.written
    }
}
```

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/types/room_lookup.jadpo hidden
/// Which room to read.
public type RoomLookup = Object {
    room_name: RoomRef {
        personal: none
    }
}
```

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/types/room_ref.jadpo hidden
/// The thermostat's name for a room.
public type RoomRef = Text {
    max_length: 40
}
```

| Line | What it does |
|---|---|
| `wire: Wire.unix_seconds` | Reads a number of seconds since 1970 |
| `wire_name: "ts"` | The thermostat's name for the field |
| `unit: TemperatureUnit.celsius` | The unit the bare number is in |
| `wire: Wire.percent` | Reads `85` as 85% |
| `min: -20degC` | The type's limits still apply to what is read |

The recording is the answer as the thermostat sent it, and `jadpo test` decodes
all of it. Your app's code sees a time a quarter of a second after 09:00, a
temperature of 21.5 °C, `heating` as `true`, and a battery at 85%. [Quantities
and money sent as bare numbers](#quantities-and-money-sent-as-bare-numbers) has
the details of units and places.

### A field's own functions: `decode:` and `encode:`

For anything else, write a pair of functions in the package's own `libraries/`.
`decode:` turns what the provider sends into the field's type, and may fail.
`encode:` turns it back, and may not:

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/parcel.jadpo
/// A parcel and where it is.
public type Parcel = Object {
    id: ParcelRef
    status: Status
    collect_at: CollectionTime {
        wire: Wire.unix_seconds
        wire_name: "collectAt"
    }
    weight: Weight {
        wire: Wire.number
    }
    price: ParcelPrice {
        wire: Wire.minor_units
    }
    slot: SlotWindow {
        decode: courier_windows.parse_window
        encode: courier_windows.format_window
    }
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/libraries/courier_windows.jadpo
/// The courier's collection windows, which it writes as "AM" and "PM".
library courier_windows {
    /// The window the courier's code names.
    function parse_window(code: WindowCode) fails WindowUnknown -> SlotWindow {
        if (code == "AM") {
            return SlotWindow.morning
        }
        if (code == "PM") {
            return SlotWindow.afternoon
        }
        reject WindowUnknown
    }

    /// The courier's code for a window.
    function format_window(pickup_window: SlotWindow) -> WindowCode {
        if (pickup_window == SlotWindow.morning) {
            return "AM"
        }
        return "PM"
    }
}
```

### A whole answer: `wire_output:`

When the whole answer needs reshaping, `wire_output:` is its type as sent, and
`decode:` turns that into `output:`:

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/resources/tracking.jadpo
public resource tracking {
    get: {
        method: HttpMethod.get
        path: "/v1/parcels/{id}/tracking"
        input: ParcelLookup
        wire_output: TrackingTable
        output: List<TrackingEvent>
        decode: tracking_sheets.to_events
        output_at: "data"
        changes: false
        source: PackageSource.written
    }
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/libraries/tracking_sheets.jadpo
/// The courier's tracking history, as a list of where a parcel was seen.
library tracking_sheets {
    /// Each sighting as an event.
    function to_events(history_sheet: TrackingTable) -> List<TrackingEvent> {
        return list.map(
            history_sheet.sightings,
            sighting -> TrackingEvent {
                hub: sighting.hub
            }
        )
    }
}
```

#### Only what you read is decoded

This action reads only a parcel's `status`. So it works even for an answer
whose other fields would never decode, such as `{"id": "p-1", "status": "held",
"collectAt": "soon", "slot": "NOON"}`:

```jadpo check project=p72c2-wire file=domains/shipping/actions/parcel_status.jadpo
use app { couriers }
use shared/providers/acme_couriers

/// Where a parcel is.
action parcel_status(parcel: AcmeCouriers.ParcelRef) -> AcmeCouriers.Status {
    var tracked_parcel: AcmeCouriers.Parcel = couriers.parcels.get(
        AcmeCouriers.ParcelLookup {
            id: parcel
        }
    )
    return tracked_parcel.status
}
```

```jadpo check project=p72c2-wire file=domains/shipping/actions/parcel_history.jadpo hidden
use app { couriers }
use shared/providers/acme_couriers

/// Where a parcel has been.
action parcel_history(parcel: AcmeCouriers.ParcelRef) -> List<AcmeCouriers.TrackingEvent> {
    return couriers.tracking.get(
        AcmeCouriers.ParcelLookup {
            id: parcel
        }
    )
}
```

```jadpo check project=p72c2-wire file=app.jadpo hidden
application {
    connections: {
        couriers: {
            package: AcmeCouriers.v1
            domains: [shipping]
            credential: config.couriers_api_key
            environment: config.couriers_environment
        }
    }
}
```

```jadpo check project=p72c2-wire file=config.jadpo hidden
config {
    couriers_api_key: Text {
        secret: true
    }
    couriers_environment: ProviderEnvironment
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/package.jadpo hidden
/// Acme Couriers' tracking API.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/provider.jadpo hidden
/// Acme Couriers' tracking API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/resources/parcels.jadpo hidden
public resource parcels {
    get: {
        method: HttpMethod.get
        path: "/v1/parcels/{id}"
        input: ParcelLookup
        output: Parcel
        changes: false
        source: PackageSource.written
    }
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/parcel_lookup.jadpo hidden
/// Which parcel to look up.
public type ParcelLookup = Object {
    id: ParcelRef {
        personal: none
    }
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/parcel_ref.jadpo hidden
/// The courier's reference for a parcel.
public type ParcelRef = Text {
    max_length: 40
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/status.jadpo hidden
/// Where a parcel is, in the courier's words.
public type Status = Text {
    max_length: 40
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/collection_time.jadpo hidden
/// When a parcel is collected.
public type CollectionTime = Instant {}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/weight.jadpo hidden
/// A parcel's weight in kilograms.
public type Weight = Decimal {
    scale: 2
    min: 0.0
    max: 1000.0
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/parcel_price.jadpo hidden
/// What sending a parcel costs, in pounds.
public type ParcelPrice = Money {
    currency: Currency.gbp
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/slot_window.jadpo hidden
/// When in the day a collection comes.
public type SlotWindow = Enum {
    morning
    afternoon
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/window_code.jadpo hidden
/// A collection window as the courier writes it.
public type WindowCode = Text {
    max_length: 2
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/tracking_table.jadpo hidden
/// The courier's tracking history as it sends it.
public type TrackingTable = Object {
    sightings: List<Scan>
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/scan.jadpo hidden
/// One sighting as the courier sends it.
public type Scan = Object {
    hub: Text {
        wire_name: "where"
    }
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/types/tracking_event.jadpo hidden
/// Where a parcel was seen.
public type TrackingEvent = Object {
    hub: Text
}
```

```jadpo check project=p72c2-wire file=shared/providers/acme_couriers/v1/failures/window_unknown.jadpo hidden
/// A collection window this package doesn't know.
type WindowUnknown = Failure {
    kind: FailureKind.invalid_value
    message: "The courier named a collection window this package doesn't know."
}
```

### Parts sent separately: `wire_parts:`

Some providers send one value as separate members. Stripe sends `"amount":
1050, "currency": "gbp"` side by side. In Jadpo that is one field, whose
`wire_parts:` names the member for each part. Two fields can share a member, as
these amounts share a currency:

```jadpo check project=p72e-parts file=shared/providers/tidepay/v1/types/charge.jadpo
/// A charge to a card.
public type Charge = Object {
    id: ChargeId
    amount: Amount {
        wire_parts: {
            amount: "amount"
            currency: "currency"
        }
    }
    amount_refunded: Amount {
        wire_parts: {
            amount: "amount_refunded"
            currency: "currency"
        }
    }
    merchant: Point? {
        wire_parts: {
            latitude: "lat"
            longitude: "lng"
        }
    }
}
```

```jadpo check project=p72e-parts file=shared/providers/tidepay/v1/resources/charges.jadpo
public resource charges {
    get: {
        method: HttpMethod.get
        path: "/v1/charges/{id}"
        input: ChargeLookup
        output: Charge
        changes: false
        source: PackageSource.written
    }
}
```

```jadpo check project=p72e-parts file=domains/billing/actions/refunded_so_far.jadpo
use app { payments }
use shared/providers/tidepay

/// How much of a charge has been refunded.
action refunded_so_far(charge: Tidepay.ChargeId) -> Tidepay.Amount {
    var paid_charge: Tidepay.Charge = payments.charges.get(
        Tidepay.ChargeLookup {
            id: charge
        }
    )
    return paid_charge.amount_refunded
}
```

```jadpo check project=p72e-parts file=app.jadpo hidden
application {
    connections: {
        payments: {
            package: Tidepay.v1
            domains: [billing]
            credential: config.payments_api_key
            environment: config.payments_environment
        }
    }
}
```

```jadpo check project=p72e-parts file=config.jadpo hidden
config {
    payments_api_key: Text {
        secret: true
    }
    payments_environment: ProviderEnvironment
}
```

```jadpo check project=p72e-parts file=shared/providers/tidepay/v1/package.jadpo hidden
/// Tidepay's card payments.
package Tidepay.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p72e-parts file=shared/providers/tidepay/v1/provider.jadpo hidden
/// How Tidepay is reached and called.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.tidepay.example"
        sandbox: "https://sandbox.tidepay.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=p72e-parts file=shared/providers/tidepay/v1/types/charge_lookup.jadpo hidden
/// Which charge.
public type ChargeLookup = Object {
    id: ChargeId {
        personal: none
    }
}
```

```jadpo check project=p72e-parts file=shared/providers/tidepay/v1/types/charge_id.jadpo hidden
/// Tidepay's reference for a charge.
public type ChargeId = Text {
    max_length: 40
}
```

```jadpo check project=p72e-parts file=shared/providers/tidepay/v1/types/amount.jadpo hidden
/// An amount charged.
public type Amount = Money {}
```

So `{"id": "ch_1", "amount": 1050, "amount_refunded": 250, "currency": "gbp",
"lat": 51.5, "lng": -0.125}` is a `Charge` of £10.50, with £2.50 refunded, at a
merchant at 51.5° N, 0.125° W. It is sent back as the same six members. Two
amounts in different currencies can't be sent, since they share one member, and
the call stops with a fault.

It works for any standard type made of named parts: `Money`'s `amount`, in
minor units, and `currency`; a `Point`'s `latitude` and `longitude`; an
`InstantRange`'s `start` and `end`. If none of a field's members is sent, the
field is `none` where it may be. If only some are, that is a fault naming the
missing one.

### How decoding runs

- **Only towards the provider.** These forms apply to an operation's input, its
  answer and its webhooks. Your app's own answers, events and `json.write`
  write each field in Jadpo's usual form.
- **A function that fails** is a fault naming the operation and the field,
  never the value.
- **Reading one field decodes one field.** That holds while your code only
  reads fields of the answer's variable (`tracked_parcel.status`). Returning
  the answer, or passing it on, decodes all of it. Fields inside a field are
  decoded with it, and an operation's own `decode:` reads the whole answer.

## Quantities and money sent as bare numbers
<!-- topic: quantities-and-money-sent-as-bare-numbers -->

Many services send a quantity or an amount of money as a plain number. This
topic has the details of how [the built-in
encodings](#the-built-in-encodings-wire) read them.

### A quantity in a named unit: `unit:`

A bare number always means some unit, such as degrees Celsius or
kilowatt-hours. Say which with `unit:`, beside `wire: Wire.number` or `wire:
Wire.text`:

- **Reading** converts the number to the kind's base unit, and rounds it to the
  places the kind keeps ([Physical
  quantities](19-standard-library.md#physical-quantities)). `21.5` degrees
  Celsius is 294.65 K, and `70.1` degrees Fahrenheit is held as 294.317 K.
- **The type's `min:` and `max:` apply.** A reading outside them is a fault
  naming the rule, and so is a number larger than the kind can hold (`max`).
- **Writing** sends the value in the same unit, so a reading goes back as it
  came: 294.317 K is written as `70.1` degrees Fahrenheit. `Wire.number` writes
  a JSON number with no trailing zeros, and `Wire.text` the same digits as
  text.
- **A temperature difference is its own type.** If a field says how far a
  temperature moved, use `TemperatureDifference` with a
  `TemperatureDifferenceUnit`. Then `2` is 2 K and never 275.15 K.

Leave `unit:` out only where the provider names the unit itself, with no
`wire:` on the field. These are `package.wire_invalid`: `Wire.number` or
`Wire.text` on a quantity with no `unit:`, a `unit:` of another kind, and a
`unit:` anywhere else.

### Money in major units

Many services send an amount as pounds, euros or dollars, `12.50`, and not as
pence or cents. On a `Money` field whose type fixes its `currency:`, read that
with `wire: Wire.number`, or with `wire: Wire.text` for `"12.50"`.

- **Fewer places are fine:** `12.5` and `12` are £12.50 and £12.00.
- **More places are refused, never rounded.** `12.505` for pounds is the fault
  `too_many_places`, and so is `12.500` ([Money
  operations](19-standard-library.md#money-operations)). Rounding would change
  what was charged. How many places depends on the currency: two for pounds,
  none for yen, three for Bahraini dinars.
- **The type's `min:` and `max:` apply,** and an amount past `Money`'s own
  limit is the fault `max`.
- **Writing** sends exactly the currency's places: `12.50`, or `500` for yen.

Here a tariff's `"price_per_kwh": 0.24` is 24p, and `0.245` is refused:

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/types/tariff.jadpo
/// What the thermostat's energy tariff charges.
public type Tariff = Object {
    price_per_kwh: TariffPrice {
        wire: Wire.number
    }
}
```

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/types/tariff_price.jadpo
/// A price in pounds.
public type TariffPrice = Money {
    currency: Currency.gbp
}
```

```jadpo check project=wr1-readings file=shared/providers/acme_heating/v1/resources/tariffs.jadpo hidden
public resource tariffs {
    current: {
        method: HttpMethod.get
        path: "/v1/tariff"
        output: Tariff
        changes: false
        source: PackageSource.written
    }
}
```

On money whose type doesn't fix its currency, `Wire.number` or `Wire.text` is
`package.wire_invalid`. If the provider sends the currency beside the amount,
`"total": 12.50, "currency": "gbp"`, read it with the operation's own decoder
([A whole answer](#a-whole-answer-wire_output)). `wire_parts:` won't do there,
because it reads minor units.

## A provider's failures
<!-- topic: a-providers-failures -->

A package declares the failures its provider can answer with, in `failures/`,
and each operation lists its own in `failures:`. By default Jadpo reads the
failure's code from the answer, at the package's `error_code:`: `slot_taken` is
`SlotTaken`.

Many providers send no such code. postcodes.io answers a postcode it doesn't
have with `404` and a sentence, `{"status": 404, "error": "Postcode not
found"}`. So a failure can say how the provider writes it:

| Written | Means |
|---|---|
| `wire_status: 404` | The HTTP status the provider refuses with: a `4xx` but `401`, `403`, `408` and `429`, which the driver reads first |
| `wire_name: "Postcode not found"` | The provider's own text at `error_code:`, exactly as it writes it, where that isn't the failure's code |

```jadpo check project=p72f-failures file=shared/providers/postcodes_io/v1/failures/postcode_not_found.jadpo
/// postcodes.io holds no such postcode.
public type PostcodeNotFound = Failure {
    kind: FailureKind.not_found
    wire_status: 404
    wire_name: "Postcode not found"
}
```

```jadpo check project=p72f-failures file=shared/providers/postcodes_io/v1/failures/invalid_postcode.jadpo
/// The text isn't a postcode postcodes.io can read.
public type InvalidPostcode = Failure {
    kind: FailureKind.invalid_value
    wire_name: "Invalid postcode"
}
```

```jadpo check project=p72f-failures file=shared/providers/postcodes_io/v1/failures/nothing_found.jadpo
/// postcodes.io found nothing at that address.
public type NothingFound = Failure {
    kind: FailureKind.not_found
    wire_status: 404
}
```

```jadpo check project=p72f-failures file=shared/providers/postcodes_io/v1/resources/postcodes.jadpo
public resource postcodes {
    get: {
        method: HttpMethod.get
        path: "/postcodes/{postcode}"
        input: PostcodeLookup
        output: PostcodeAnswer
        changes: false
        failures: [PostcodeNotFound, InvalidPostcode, NothingFound]
        source: PackageSource.written
    }
}
```

Your app still uses the code from the failure's name, `postcode_not_found`, to
map it and to script it in a test.

**Which failure an answer is.** Jadpo picks the most specific one that fits:

1. one whose `wire_status:` and `wire_name:` both match;
2. one whose text matches, at any status: its `wire_name:`, or its code when it
   gives neither key;
3. one whose `wire_status:` matches and that gives no `wire_name:`.

| Answer | Read as |
|---|---|
| `404` with `"Postcode not found"` | `PostcodeNotFound` |
| Any status with `"Invalid postcode"` | `InvalidPostcode` |
| Any other `404`, such as `"Outcode not found"` | `NothingFound` |
| Anything else | A fault naming the operation and the provider's text |

Two failures of one operation that would be read the same way are
`package.operation_invalid`.

The app maps them at the call:

```jadpo check project=p72f-failures file=domains/addresses/actions/place_postcode.jadpo
use app { postcodes }
use addresses/failures { AddressUnknown, AddressUnreadable }
use shared/providers/postcodes_io

/// Where a postcode someone typed is.
action place_postcode(
    postcode: PostcodesIo.Postcode
) fails AddressUnknown, AddressUnreadable -> PostcodesIo.PostcodeAnswer {
    return attempt postcodes.postcodes.get(
        PostcodesIo.PostcodeLookup {
            postcode: postcode
        }
    ) {
        postcode_not_found: AddressUnknown
        invalid_postcode: AddressUnreadable
        nothing_found: AddressUnknown
    }
}
```

```jadpo check project=p72f-failures file=domains/addresses/actions/place_postcode.test.jadpo
use app { postcodes }
use addresses/failures { AddressUnknown, AddressUnreadable }

test "a postcode postcodes.io doesn't hold is unknown" {
    fakes: {
        postcodes.postcodes.get: [postcode_not_found]
    }
    assert place_postcode("ZZ1 1ZZ") fails AddressUnknown
}

test "a postcode it can't read is unreadable" {
    fakes: {
        postcodes.postcodes.get: [invalid_postcode]
    }
    assert place_postcode("SW1A") fails AddressUnreadable
}
```

```jadpo check project=p72f-failures file=domains/addresses/failures/address_unknown.jadpo hidden
/// No such postcode is in use.
type AddressUnknown = Failure {
    kind: FailureKind.not_found
    message: "That postcode isn't in use."
}
```

```jadpo check project=p72f-failures file=domains/addresses/failures/address_unreadable.jadpo hidden
/// The text isn't a postcode.
type AddressUnreadable = Failure {
    kind: FailureKind.invalid_value
    message: "That isn't a postcode."
}
```

```jadpo check project=p72f-failures file=app.jadpo hidden
application {
    connections: {
        postcodes: {
            package: PostcodesIo.v1
            domains: [addresses]
            environment: config.postcodes_environment
        }
    }
}
```

```jadpo check project=p72f-failures file=config.jadpo hidden
config {
    postcodes_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
```

```jadpo check project=p72f-failures file=shared/providers/postcodes_io/v1/package.jadpo hidden
/// postcodes.io's UK postcode lookups.
package PostcodesIo.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p72f-failures file=shared/providers/postcodes_io/v1/provider.jadpo hidden
/// postcodes.io's public API, which takes no credential.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.postcodes.io"
        sandbox: "https://api.postcodes.io"
    }
    error_code: "error"
}
```

```jadpo check project=p72f-failures file=shared/providers/postcodes_io/v1/types/postcode.jadpo hidden
/// A postcode as someone typed it.
public type Postcode = Text {
    max_length: 20
}
```

```jadpo check project=p72f-failures file=shared/providers/postcodes_io/v1/types/postcode_lookup.jadpo hidden
/// Which postcode to look up.
public type PostcodeLookup = Object {
    postcode: Postcode {
        personal: PersonalData.contact
    }
}
```

```jadpo check project=p72f-failures file=shared/providers/postcodes_io/v1/types/postcode_answer.jadpo hidden
/// A postcode postcodes.io holds.
public type PostcodeAnswer = Object {
    postcode: Postcode
    parish: Text?
}
```

## What package code may do
<!-- topic: what-package-code-may-do -->

A provider package may act on its own API, but never on your app's data.

| A package may | It may not |
|---|---|
| Call its own operations from a `public action` in `actions/`, in any order, and return a result or fail | Call any other connection, send email, or read settings or secrets |
| Subscribe to its own webhooks, call its API to add to them, and emit its own declared events | Emit your app's events, or emit anything because your app called it |
| Use its own declarations, the built-in types and the standard library | Name anything of your app: `shared/`, a domain, a root file or another package ([`package.reads_app`](../errors/package.reads_app.md)) |
| Return data, for your app's action to save | Own an entity or a table, or read or write your app's data |

- **Package code runs only when started:** when your app calls it, or when a
  webhook or a poll that your app subscribes to brings something.
- **An action that emits can't be `public`.** Only the package's subscribers
  and polls run it. If you want an event after a call, emit it in your app's
  own action, where a reviewer sees it.
- **Your app's values reach a package only as arguments,** of the package's own
  types or as an `AnyObject` ([Other built-in
  types](02-values-and-types.md#other-built-in-types)). Your app answers for a
  `Password` it passes on ([Sending a password to a
  provider](19-standard-library.md#sending-a-password-to-a-provider)).
- **Your app's own integrations follow the same rules,** so you can publish one
  unchanged.

A package's API can also be [a container that Jadpo
runs](#running-a-service-in-a-container).

In this sketch, Stripe's package has an action that makes several calls in the
order Stripe needs. Its subscriber hears the raw `InvoicePaid` webhook, which
isn't public, and announces a public `SubscriptionRenewed`:

```jadpo fragment
// packages/stripe/v2024_06_20/actions/start_subscription.jadpo
/// Creates the customer, attaches the card, starts the subscription and
/// finalises its first invoice, in the order Stripe requires.
public action start_subscription(input: StartSubscription) fails CardDeclined -> StartedSubscription { ... }

// packages/stripe/v2024_06_20/subscribers/renewal.jadpo
subscriber renewal {
    on: InvoicePaid
    run: announce_renewal(event)
}

// domains/billing/actions/subscribe.jadpo
var started: Stripe.StartedSubscription = attempt stripe.start_subscription(request) {
    card_declined: PaymentDeclined
}
```

### A package action, compiled

Here a package's action creates a customer, then attaches a card to it. The app
calls it through the connection, and maps its failure:

```jadpo check project=p76-actions file=app.jadpo hidden
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        pay: {
            package: AcmePay.v1
            domains: [billing]
            credential: config.pay_api_key
            environment: config.pay_environment
        }
    }
    events: {
        store: main
    }
    steps: {
        encryption_key: config.step_encryption_key
    }
}
```

```jadpo check project=p76-actions file=config.jadpo hidden
config {
    pay_api_key: Text {
        secret: true
    }
    pay_environment: ProviderEnvironment
    step_encryption_key: SigningKey
}
```

```jadpo check project=p76-actions file=shared/providers/acme_pay/v1/package.jadpo hidden
/// Acme Pay's payments API.
package AcmePay.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p76-actions file=shared/providers/acme_pay/v1/provider.jadpo hidden
/// Acme Pay's payments API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-pay.example"
        sandbox: "https://sandbox.acme-pay.example"
    }
    credential: CredentialScheme.bearer
    idempotency: {
        header: "Idempotency-Key"
        window: 24h
    }
    error_code: "error.code"
}
```

```jadpo check project=p76-actions file=shared/providers/acme_pay/v1/types/pay_request.jadpo hidden
/// What each call takes.
public type PayRequest = Object {
    reference: Reference {
        personal: none
    }
}
```

```jadpo check project=p76-actions file=shared/providers/acme_pay/v1/types/pay_reply.jadpo hidden
/// What each call gives.
public type PayReply = Object {
    id: Reference
}
```

```jadpo check project=p76-actions file=shared/providers/acme_pay/v1/types/reference.jadpo hidden
/// Acme Pay's reference for a record.
public type Reference = Text {
    max_length: 40
}
```

```jadpo check project=p76-actions file=shared/providers/acme_pay/v1/failures/declined_card.jadpo hidden
/// The card was declined.
public type DeclinedCard = Failure {
    kind: FailureKind.rejected
    message: "The card was declined."
}
```

```jadpo check project=p76-actions file=shared/providers/acme_pay/v1/resources/customers.jadpo hidden
resource customers {
    create: {
        method: HttpMethod.post
        path: "/v1/customers"
        input: PayRequest
        output: PayReply
        changes: true
        idempotent: true
        source: PackageSource.written
    }
}
```

```jadpo check project=p76-actions file=shared/providers/acme_pay/v1/resources/cards.jadpo hidden
public resource cards {
    attach: {
        method: HttpMethod.post
        path: "/v1/cards"
        input: PayRequest
        output: PayReply
        changes: true
        idempotent: true
        failures: [DeclinedCard]
        source: PackageSource.written
    }
}
```

```jadpo check project=p76-actions file=domains/billing/failures/payment_refused.jadpo hidden
/// The payment provider refused the card.
type PaymentRefused = Failure {
    kind: FailureKind.rejected
    message: "The card was refused."
}
```

```jadpo check project=p76-actions file=domains/billing/events/plan_chosen.jadpo hidden
use shared/providers/acme_pay

/// A customer chose a plan.
type PlanChosen = Event {
    tier: AcmePay.Reference
}
```

```jadpo check project=p76-actions file=domains/billing/events/events.jadpo_record hidden
// Generated by Jadpo from the events of domain billing; update it with `jadpo records update`, never by hand.
record events 1

event PlanChosen
    tier: Text { max_length: 40 }
```

```jadpo check project=p76-actions file=domains/billing/subscribers/open_subscription.jadpo hidden
use billing/actions { subscribe }
use billing/events { PlanChosen }

/// Starts the subscription a customer chose.
subscriber open_subscription {
    on: PlanChosen
    run: subscribe(event.tier)
}
```

```jadpo check project=p76-actions file=shared/providers/acme_pay/v1/actions/start_subscription.jadpo
/// Creates the customer, then attaches the card to it.
public action start_subscription(input: PayRequest) fails DeclinedCard -> PayReply {
    var customer: PayReply = customers.create(input)
    return attempt cards.attach(
        PayRequest {
            reference: customer.id
        }
    )
}
```

| Line | What it does |
|---|---|
| `var customer: PayReply = customers.create(input)` | Inside a package, operations are named without the connection |
| `return attempt cards.attach(` | Uses the first answer in the second call |

```jadpo check project=p76-actions file=domains/billing/actions/subscribe.jadpo
use app { pay }
use billing/failures { PaymentRefused }
use shared/providers/acme_pay

/// Starts a subscription: two steps, run by a subscriber.
decline step.late_failure: "A declined card leaves an empty customer at Acme Pay, which costs nothing"
action subscribe(tier: AcmePay.Reference) fails PaymentRefused -> AcmePay.PayReply {
    return attempt pay.start_subscription(
        AcmePay.PayRequest {
            reference: tier
        }
    ) {
        declined_card: PaymentRefused
    }
}
```

The card can be declined after the customer was created. So the app's call gets
the warning `step.late_failure`: something may have taken effect by the time
the action fails ([Background work](12-jobs-and-events.md)). An empty customer
does no harm here, so the app declines the warning, with that reason. The two
calls are steps of `subscribe` ([Several changing calls through a
package](#several-changing-calls-through-a-package)). [Package actions and
recipes](#package-actions-and-recipes) has the details.

### A package subscriber, compiled

Here a package's subscriber hears an event from its webhooks, looks the
subscription up, and emits an event of the package's own. The app's subscriber
keeps that one:

```jadpo check project=p76b-subscribers file=app.jadpo hidden
application {
    connections: {
        payments: {
            package: AcmePay.v1
            domains: [billing]
            credential: config.payments_key
            environment: config.payments_environment
            webhooks: {
                secret: config.payments_webhook_secret
            }
        }
    }
}
```

```jadpo check project=p76b-subscribers file=config.jadpo hidden
config {
    payments_environment: ProviderEnvironment
    payments_key: Text {
        secret: true
    }
    payments_webhook_secret: Text {
        secret: true
    }
}
```

```jadpo check project=p76b-subscribers file=shared/providers/acme_pay/v1/package.jadpo hidden
/// Acme Pay's payments API.
package AcmePay.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p76b-subscribers file=shared/providers/acme_pay/v1/provider.jadpo hidden
/// Acme Pay's API, which signs its webhooks as Stripe does.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-pay.example"
        sandbox: "https://sandbox.acme-pay.example"
    }
    credential: CredentialScheme.bearer
    webhooks: {
        check: SignatureScheme.stripe
        event_id: "id"
        event_type: "type"
        occurred_at: "created"
    }
}
```

```jadpo check project=p76b-subscribers file=shared/providers/acme_pay/v1/types/reference.jadpo hidden
/// Acme Pay's reference for a record.
public type Reference = Text {
    max_length: 40
}
```

```jadpo check project=p76b-subscribers file=shared/providers/acme_pay/v1/types/subscription_asked.jadpo hidden
/// Which subscription to look up.
type SubscriptionAsked = Object {
    id: Reference {
        personal: none
    }
}
```

```jadpo check project=p76b-subscribers file=shared/providers/acme_pay/v1/types/subscription.jadpo hidden
/// A subscription, as Acme Pay keeps it.
type Subscription = Object {
    id: Reference
    tier: Reference
}
```

```jadpo check project=p76b-subscribers file=shared/providers/acme_pay/v1/resources/subscriptions.jadpo hidden
resource subscriptions {
    retrieve: {
        method: HttpMethod.post
        path: "/v1/subscriptions/lookup"
        input: SubscriptionAsked
        output: Subscription
        source: PackageSource.written
    }
}
```

```jadpo check project=p76b-subscribers file=shared/providers/acme_pay/v1/events/invoice_paid.jadpo
/// An invoice was paid: all Acme Pay's webhook says, kept to the package.
type InvoicePaid = Event {
    wire_name: "invoice.paid"
    occurred_at: Instant
    subscription: Reference
}
```

```jadpo check project=p76b-subscribers file=shared/providers/acme_pay/v1/events/subscription_renewed.jadpo
/// A subscription was renewed, with its tier: the package's own event.
public type SubscriptionRenewed = Event {
    subscription: Reference
    tier: Reference
    paid_at: Instant
}
```

```jadpo check project=p76b-subscribers file=shared/providers/acme_pay/v1/actions/announce_renewal.jadpo
/// Looks up the subscription an invoice paid for, and announces it.
action announce_renewal(event: InvoicePaid) -> Unit {
    var renewed_subscription: Subscription = subscriptions.retrieve(
        SubscriptionAsked {
            id: event.subscription
        }
    )
    emit SubscriptionRenewed {
        subscription: renewed_subscription.id
        tier: renewed_subscription.tier
        paid_at: event.occurred_at
    }
}
```

```jadpo check project=p76b-subscribers file=shared/providers/acme_pay/v1/subscribers/renewal.jadpo
/// Turns a paid invoice into a renewal.
subscriber renewal {
    on: InvoicePaid
    run: announce_renewal(event)
}
```

```jadpo check project=p76b-subscribers file=domains/billing/entities/renewal.jadpo hidden
use shared/providers/acme_pay

/// A subscription renewed at Acme Pay.
entity Renewal {
    id: Uuid
    subscription: AcmePay.Reference
    tier: AcmePay.Reference
    paid_at: Instant

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

```jadpo check project=p76b-subscribers file=domains/billing/actions/record_renewal.jadpo hidden
use billing/entities { Renewal }
use shared/providers/acme_pay

/// Keeps a renewal Acme Pay announced.
action record_renewal(event: AcmePay.SubscriptionRenewed) -> Renewal {
    return Renewal.create {
        set: {
            subscription: event.subscription
            tier: event.tier
            paid_at: event.paid_at
        }
    }
}
```

```jadpo check project=p76b-subscribers file=domains/billing/subscribers/renewed.jadpo migrate=initial
use billing/actions { record_renewal }
use shared/providers/acme_pay

/// Keeps each renewal Acme Pay announces.
subscriber renewed {
    on: AcmePay.SubscriptionRenewed
    run: record_renewal(event)
}
```

- **`InvoicePaid` isn't `public`,** so only the package hears it. Its
  `wire_name:` marks an event the provider sends.
- **`renewal` runs `announce_renewal`** once for each signed webhook. The
  lookup goes through the connection the webhook came in on.
- **`SubscriptionRenewed` is `public`,** and reaches the app's `renewed`
  subscriber as any event does. It has no `wire_name:`, because the package
  makes it.

[Package subscribers and recipes in
`sample/`](#package-subscribers-and-recipes-in-sample) has the details.

### Polls

Some APIs send no webhooks. A **poll** asks one regularly, and emits an event
when the answer changes. The package names the operation, how often to call it,
and the event:

```jadpo fragment
// packages/exchange_rates/v1/provider.jadpo
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.rates.example"
    }
    credential: CredentialScheme.bearer
    polls: {
        latest: {
            call: rates.latest
            every: 1d
            emits: RatesPublished
        }
    }
}
```

A poll runs only while something subscribes to its event. Your connection can
change how often.

Use polls for feeds that don't depend on your data, such as exchange rates or a
price list. To check each of your own records, such as each parcel in transit,
write a schedule in your app that calls the package.

Here an app hears each change to Acme Fuel's prices, and polls every six hours,
not once a day:

```jadpo check project=p76c-polls file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        fuel: {
            package: FuelPrices.v1
            domains: [pricing]
            credential: config.fuel_key
            environment: config.fuel_environment
            max_concurrent: 2
            polls: {
                latest: 6h
            }
        }
    }
    events: {
        store: main
    }
}
```

```jadpo check project=p76c-polls file=config.jadpo hidden
config {
    fuel_environment: ProviderEnvironment
    fuel_key: Text {
        secret: true
    }
}
```

```jadpo check project=p76c-polls file=shared/providers/fuel_prices/v1/package.jadpo hidden
/// Acme Fuel's price list.
package FuelPrices.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p76c-polls file=shared/providers/fuel_prices/v1/provider.jadpo
/// Acme Fuel's price list, which sends no webhooks.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.fuel-prices.example"
        sandbox: "https://sandbox.fuel-prices.example"
    }
    credential: CredentialScheme.bearer
    max_concurrent: 4
    polls: {
        latest: {
            call: pump_prices.latest
            every: 1d
            emits: PricesPublished
        }
    }
}
```

```jadpo check project=p76c-polls file=shared/providers/fuel_prices/v1/types/price_list.jadpo hidden
/// The day's prices, as the API gives them.
type PriceList = Object {
    region: Text
    diesel_pence: Int
    petrol_pence: Int
    fetched_at: Instant
}
```

```jadpo check project=p76c-polls file=shared/providers/fuel_prices/v1/resources/pump_prices.jadpo hidden
resource pump_prices {
    latest: {
        method: HttpMethod.get
        path: "/v1/prices/latest"
        output: PriceList
        source: PackageSource.written
    }
}
```

```jadpo check project=p76c-polls file=shared/providers/fuel_prices/v1/events/prices_published.jadpo
/// The day's pump prices, published.
public type PricesPublished = Event {
    region: Text
    diesel_pence: Int
    petrol_pence: Int
}
```

```jadpo check project=p76c-polls file=domains/pricing/entities/pump_price.jadpo hidden
/// A region's pump prices, as Acme Fuel published them.
entity PumpPrice {
    id: Uuid
    region: Text
    diesel_pence: Int
    petrol_pence: Int

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

```jadpo check project=p76c-polls file=domains/pricing/actions/keep_prices.jadpo hidden
use pricing/entities { PumpPrice }
use shared/providers/fuel_prices

/// Keeps the prices Acme Fuel published.
action keep_prices(event: FuelPrices.PricesPublished) -> PumpPrice {
    return PumpPrice.create {
        set: {
            region: event.region
            diesel_pence: event.diesel_pence
            petrol_pence: event.petrol_pence
        }
    }
}
```

```jadpo check project=p76c-polls file=domains/pricing/subscribers/prices_published.jadpo migrate=initial
use pricing/actions { keep_prices }
use shared/providers/fuel_prices

/// Keeps each change of price.
subscriber prices_published {
    on: FuelPrices.PricesPublished
    run: keep_prices(event)
}
```

The event is made from the operation's answer, and only what the event holds
counts as a change. The operation must take nothing and change nothing. If a
call fails, Jadpo tries again a minute later.

With `max_concurrent: 1`, a call waits its turn, and a delivery that would call
through the connection waits too. [How polls and `max_concurrent:`
run](#how-polls-and-max_concurrent-run) has the details.

### Recipes

A package may have `recipes/`: complete examples of schedules, actions and
entities that use it. `jadpo package recipe <package> <recipe> --into <domain>`
copies one into your domain, and from then on it is your own code. Library
packages may have them too.

`jadpo package check` compiles each recipe, copied into the package's `sample/`
app, and runs its tests there. A package with recipes and no sample is
`publish.sample_missing`. The surface lists each recipe.

## Several changing calls through a package
<!-- topic: several-changing-provider-calls -->

Some jobs need several calls that each change something, in order: create a
customer, attach a card, start a subscription. If the action stops halfway,
running it again must not repeat the first ones.

Jadpo handles that for you. It records each call before sending it. When the
action runs again, it uses the recorded answers and carries on from where it
stopped. The rules are the same for your app's own action and for the package
actions it calls, which count as one sequence. [Several changing calls in one
action](12-jobs-and-events.md#several-changing-calls-in-one-action) says where
you may write one. This topic is about the provider's side.

Each outside call from the first changing one on is a **step**. The **record**
is the steps kept for one run of the action. A step is **in doubt** when it was
sent and no answer was recorded.

### What you may write

- **Up to 8 changing calls,** counted on the action's longest path, package
  actions' calls included.
- **Each must be `idempotent: true`** in its package: it sends a key, or it is
  safe to repeat as it is, such as a `DELETE`. A changing call that isn't must
  be the only changing call in its action, as with GitHub, Twilio Messages and
  Postmark. Send a receipt from a subscriber of the action's event, not as a
  last step.
- **To undo something, write it as a step.** Nothing is undone by itself. An
  undo needs a key like any other, and gets the same
  [warning](12-jobs-and-events.md#ending-for-good-after-a-step-took-effect).
  Map a failure that means "already undone", such as Stripe's
  `resource_missing` on a delete, as handled.

### What happens when it runs again

- **Answered steps aren't sent again.** Their stored answers are decoded and
  used, in order.
- **If anything differs, it stops as `diverged`** before sending anything:
  another operation, a different request, or a step that wasn't reached. The
  problem names the step and the fields that differ. It is held for an operator
  and not failed: deploy matching code and retry, and it finishes.
- **`clock.now` is the time of the first run,** so what a resumed action writes
  matches when the provider acted ([The current time:
  `clock.now`](10-configuration-and-time.md#the-current-time-clocknow)). Before
  the first changing step, a rerun takes a fresh time.
- **Reads count too.** A read from the provider after the first changing step
  is recorded. Reads from your database aren't ([Reads and
  writes](06-reads-and-writes.md)).

### A step in doubt

Each step has its own idempotency key, made as [Idempotency
keys](#idempotency-keys) says, with its step number.

If the provider still remembers the key, the action is tried again later and
the step is sent under the same key. "Still" means inside the package's
`window:`, less a tenth of it or an hour, whichever is smaller.

It stops as `outcome_unknown`, for an operator, when:

- the step has no key;
- the window would pass;
- the package says `replays_failures: true` and the provider answered with a
  server error, since it would only repeat that answer.

Only the provider's `new_key_on:` answer makes Jadpo send again under a new key
by itself. The provider's "key in use" answer means wait, and its "different
request" answer is `diverged`.

A single call that can be resumed follows the window rule too. For one, only
its operation, its first sending time and its key are kept, with no answer. A
record kept one way can't be continued by a build that keeps it the other way:
that is `diverged`.

### What an operator does

A record that doesn't finish is listed with each step and its answer:

```text
$ jadpo deliveries show d_7Q2
billing.subscribe, from subscriber start_subscription
Outcome unknown at step 3 of 4

  1  stripe.customers.create         answered     10:02:11  cus_P4x…
  2  stripe.payment_methods.attach   answered     10:02:12  pm_1N…
  3  stripe.subscriptions.create     no answer    10:02:12  Stripe answered 500 and repeats it for this key until 10:02 tomorrow
  4  stripe.invoices.finalize        not reached

Check in Stripe whether customer cus_P4x… has a subscription.
  It doesn't:  jadpo deliveries retry d_7Q2 --not-done
  It does:     jadpo deliveries abandon d_7Q2, then tidy up in Stripe
```

- **`retry`** runs the action again. `--not-done` sends the step in doubt under
  a new key, once you have checked that it didn't happen.
- **`abandon`** ends the action as failed, and keeps the list of what took
  effect, for you to tidy up by hand.

A record is kept at most 30 days. After that the answers are dropped and the
list of steps stays. A metric and an alert, with no setup, watch how many are
unfinished and how old the oldest is.

### What Jadpo keeps of each step

- **Before a step is sent:** its position, its operation, a fingerprint of the
  request and the time.
- **When the answer comes:** the answer as sent, success or failure, encrypted
  with `application { steps: { encryption_key: } }` ([Background
  work](12-jobs-and-events.md)). It is at most 1 MB, and a larger one is a
  fault naming the step.
- **When the action finishes,** the record is removed in the same transaction
  as its writes.

Requests are kept only as fingerprints. Nothing links the answers to a person,
so the personal-data report lists "provider answers for unfinished actions, at
most 30 days". A route whose app has no store keeps nothing between requests.

### Deploys and limits

- **A deploy needs no special command.** Each record knows which build it
  started under. Under another build, Jadpo compares the operations on each
  path, and stops as `diverged` before sending anything if they changed. Code
  and new steps after the last recorded step, writes, and failure mappings can
  change freely.
- **A run that is cut off,** by a deploy, a crash or a Workers limit, resumes.
  Only its step in doubt follows the window rule.
- **Only one runner at a time.** A route claims the client's key first
  ([HTTP](07-http.md)). A background worker that lost its turn stops before
  sending another step.
- **Time limits.** The deadline warning adds up the timeout and tries of every
  outside call on the longest path, `ai` calls included, and compares that with
  the route's `deadline:`.

### Testing it

`jadpo test` reruns every test that reaches such an action with a crash at each
step: before sending, after sending, and after recording. It checks that the
result is the same as without the crash.

Fakes remember keys as a provider does. The same key and request give the first
answer, and a different request gives the package's mismatch answer. You can
also script `lost` (the provider acted, and the answer never came) and
`in_use`. `jadpo dev`, `jadpo deliveries show` and `jadpo watch` list each step
as sent, answered, replayed or in doubt.

### How the compiler keeps these rules

`jadpo check` reports what breaks them:
[`step.context`](../errors/step.context.md),
[`step.large_output`](../errors/step.large_output.md),
[`step.store_required`](../errors/step.store_required.md),
[`step.too_many`](../errors/step.too_many.md),
[`step.unkeyed`](../errors/step.unkeyed.md),
[`step.late_failure`](../errors/step.late_failure.md),
[`effect.call_in_loop`](../errors/effect.call_in_loop.md) and
[`route.calls_past_deadline`](../errors/route.calls_past_deadline.md). An
operation whose answers may be over the limit says so with `large_output:`.

### Where else this is covered

- What an operator sees, and the metric and the alert: [Background
  work](12-jobs-and-events.md).
- `jadpo runs unfinished --build`: [Tools](14-tooling.md).
- Fakes and crashes in tests: [Testing](13-testing.md).
- Why the rules are as they are: [the design notes for Jobs and
  events](notes/12-jobs-and-events.md).

## Receiving from outside
<!-- topic: receiving-from-outside -->

A provider tells your app that something happened by sending a webhook or by
putting a message on a queue. Either way it reaches your app as an event, and
[a subscriber](12-jobs-and-events.md#subscribers) handles it like any other.
You don't write a route.

### Webhooks as events

A webhook is a request a provider such as Stripe sends your app when something
happens there, such as a payment going through. The package describes the
events and how they are signed. Your app gives the connection a webhook secret,
and Jadpo then:

1. adds the route `POST /webhooks/<connection>` to the app's `webhooks` API
   ([Webhooks](07-http.md#webhooks)). You can change its path, but not switch
   it off;
2. checks the signature, and refuses a timestamp more than five minutes old;
3. drops repeats, by the provider's event id;
4. saves each event, and runs your subscribers once it is saved. They hear only
   the events the package marks `public`.

[Receive a webhook](../guides/17-receive-a-webhook.md) does the whole job from
start to finish.

Here is all of it for Acme Pay, a payments provider with no published package,
so the app describes it itself in `shared/providers/`. Each payment Acme Pay
announces becomes a `Payment` record.

The connection is named `payments`, so the route is `POST /webhooks/payments`:

`app.jadpo`:

```jadpo check project=e77-webhooks file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        payments: {
            package: AcmePay.v1
            domains: [till]
            credential: config.acme_pay_key
            environment: config.acme_pay_environment
            webhooks: {
                secret: config.acme_pay_webhook_secret
            }
        }
    }
}
```

`config.jadpo`:

```jadpo check project=e77-webhooks file=config.jadpo
config {
    acme_pay_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
    acme_pay_key: Text {
        secret: true
    }
    acme_pay_webhook_secret: Text {
        secret: true
    }
    database_url: PostgresUrl
}
```

The package names itself, and `webhooks:` says how Acme Pay signs what it sends
and where in the body each event's id, type and time are.

`shared/providers/acme_pay/v1/package.jadpo`:

```jadpo check project=e77-webhooks file=shared/providers/acme_pay/v1/package.jadpo
/// Acme Pay's payments API.
package AcmePay.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

`shared/providers/acme_pay/v1/provider.jadpo`:

```jadpo check project=e77-webhooks file=shared/providers/acme_pay/v1/provider.jadpo
/// Acme Pay's API, which signs its webhooks as Stripe does.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-pay.example"
        sandbox: "https://sandbox.acme-pay.example"
    }
    credential: CredentialScheme.bearer
    webhooks: {
        check: SignatureScheme.stripe
        event_id: "id"
        event_type: "type"
        occurred_at: "created"
    }
}
```

Each kind of event is a type in the package's `events/` folder. `wire_name:` is
the name Acme Pay gives it, `occurred_at` is read from the place `webhooks:`
names, and `public` lets your app's subscribers hear it.

`shared/providers/acme_pay/v1/events/payment_succeeded.jadpo`:

```jadpo check project=e77-webhooks file=shared/providers/acme_pay/v1/events/payment_succeeded.jadpo
/// A payment was taken.
public type PaymentSucceeded = Event {
    wire_name: "payment.succeeded"
    occurred_at: Instant
    pence: Int {
        min: 0
    }
}
```

The rest is your app's own: an entity, an action and a subscriber. A subscriber
runs as the system caller, so the entity's `create:` names `Access.system`.

`domains/till/entities/payment.jadpo`:

```jadpo check project=e77-webhooks file=domains/till/entities/payment.jadpo migrate=initial
/// A payment Acme Pay took.
entity Payment {
    id: Uuid
    pence: Int
    paid_at: Instant

    policy: {
        create: [Access.system]
        read: [Access.public]
    }
}
```

`domains/till/actions/keep_payment.jadpo`:

```jadpo check project=e77-webhooks file=domains/till/actions/keep_payment.jadpo
use till/entities { Payment }
use shared/providers/acme_pay

/// Keeps a payment Acme Pay says it took.
action keep_payment(event: AcmePay.PaymentSucceeded) -> Payment {
    return Payment.create {
        set: {
            pence: event.pence
            paid_at: event.occurred_at
        }
    }
}
```

`domains/till/subscribers/payment_succeeded.jadpo`:

```jadpo check project=e77-webhooks file=domains/till/subscribers/payment_succeeded.jadpo
use till/actions { keep_payment }
use shared/providers/acme_pay

/// Keeps each payment Acme Pay announces.
subscriber payment_succeeded {
    on: AcmePay.PaymentSucceeded
    run: keep_payment(event)
}
```

| Line | What it does |
|---|---|
| `check: SignatureScheme.stripe` | How Acme Pay signs what it sends |
| `event_id: "id"` | Where in the body each event's id is; `type` and `created` are found the same way |
| `wire_name: "payment.succeeded"` | Acme Pay's name for the event |
| `public type PaymentSucceeded` | `public` lets the app's subscribers hear it |
| `create: [Access.system]` | A subscriber runs as the system, so only that may create a `Payment` |
| `on: AcmePay.PaymentSucceeded` | Runs `keep_payment` for each one |

Anything else in the body is ignored. `jadpo routes` lists the route as
`generated webhook`, with `signature` as its authentication.

### Describing a provider's webhooks

A package describes them in the `webhooks:` block of `provider.jadpo`:

| Key | Says |
|---|---|
| `check:` | The signature scheme, from the table below |
| `event_id:`, `event_type:`, `occurred_at:` | Where in the body each of those is |
| `handshake:` | A [handshake](#handshakes), when the provider needs one |

| `check:` | For |
|---|---|
| `SignatureScheme.stripe` | Stripe, and providers that sign as it does |
| `SignatureScheme.standard_webhooks` | Svix and others |
| `SignatureScheme.hmac_sha256` | Others that sign with HMAC-SHA256. `header:` names the header with the signature |
| `SignatureScheme.basic` | Providers that sign nothing and send a password, such as Postmark |
| `SignatureScheme.twilio` | Twilio |
| `SignatureScheme.slack` | Slack |
| `SignatureScheme.sns` | AWS SNS |

Each kind of event is a type in the package's `events/` folder, with its
`wire_name:` and `occurred_at: Instant`, when the provider says it happened.

**Events can arrive out of order.** Ignore an event older than what you have stored.

The details are in [How webhooks are received](#how-webhooks-are-received) and
[Webhook replies, handshakes and further signature
schemes](#webhook-replies-handshakes-and-further-signature-schemes).

### Webhooks that need a reply

Some providers wait for an answer in the response to the webhook itself. Twilio
waits for call instructions, and Slack for a message. The package's event names
the type of the answer with `reply:`, and your connection names the action that
answers under `replies:`, by the event's name in lower_snake_case:

```jadpo fragment
// packages/twilio/v2010/events/incoming_call.jadpo
public type IncomingCall = Event {
    wire_name: "voice.incoming"
    reply: CallReply
    from: Text
    to: Text
}

// app.jadpo
phone: {
    package: Twilio.v2010
    domains: [support]
    credential: config.twilio_credential
    webhooks: {
        secret: config.twilio_auth_token
        replies: {
            incoming_call: support.answer_call
        }
    }
}
```

- **The action** takes the event and returns the reply type. It can read and
  write like any action.
- **A repeat of the same webhook** gets the stored reply, and the action
  doesn't run again.
- **No subscriber hears such an event.** Subscribing to one is
  `subscriber.event_invalid`.
- **The reply is JSON,** or XML where the package says so ([Replies in
  XML](#replies-in-xml)).
- **A reply may show only what anyone at all may read,** because it goes back
  to whoever sent the webhook. [Policy](09-policy.md#field-restrictions) treats
  it as an output to `Access.public`. That covers everything that decided the
  reply too: one that counts records only the system may read, or tests whether
  they exist, is refused. A failure follows the same rule.

[Webhook replies, handshakes and further signature
schemes](#webhook-replies-handshakes-and-further-signature-schemes) has the
details.

Here Acme Voice rings your app, and waits to be told what the caller hears:

```jadpo check project=e77b-replies file=app.jadpo
use support

application {
    connections: {
        phone: {
            package: AcmeVoice.v1
            domains: [support]
            credential: config.phone_key
            host: config.phone_address
            webhooks: {
                secret: config.phone_auth_token
                replies: {
                    incoming_call: support.answer_call
                }
            }
        }
    }
}
```

```jadpo check project=e77b-replies file=config.jadpo hidden
config {
    phone_address: Url
    phone_auth_token: Text {
        secret: true
    }
    phone_key: Text {
        secret: true
    }
}
```

```jadpo check project=e77b-replies file=shared/providers/acme_voice/v1/package.jadpo hidden
/// Acme Voice's calls API.
package AcmeVoice.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e77b-replies file=shared/providers/acme_voice/v1/provider.jadpo
/// Acme Voice's API, which signs its webhooks as Twilio does.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    webhooks: {
        check: SignatureScheme.twilio
        event_id: "CallSid"
        event_type: "CallStatus"
    }
}
```

```jadpo check project=e77b-replies file=shared/providers/acme_voice/v1/types/call_reply.jadpo
/// What a caller hears.
public type CallReply = Object {
    spoken: Text
    hang_up: Bool {
        wire_name: "hangUp"
    }
}
```

```jadpo check project=e77b-replies file=shared/providers/acme_voice/v1/events/incoming_call.jadpo
/// A call is ringing, and waits to be told what to do.
public type IncomingCall = Event {
    wire_name: "ringing"
    reply: CallReply
    occurred_at: Instant
    call_sid: Text {
        wire_name: "CallSid"
    }
    from: Text {
        wire_name: "From"
    }
}
```

```jadpo check project=e77b-replies file=domains/support/entities/phone_log.jadpo hidden
/// A call the desk answered.
entity PhoneLog {
    id: Uuid
    call_sid: Text
    caller: Text
    rang_at: Instant

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

```jadpo check project=e77b-replies file=domains/support/actions/answer_call.jadpo migrate=initial
use support/entities { PhoneLog }
use shared/providers/acme_voice

/// Answers a call Acme Voice rings through, noting who rang.
action answer_call(event: AcmeVoice.IncomingCall) -> AcmeVoice.CallReply {
    var noted_call: PhoneLog = PhoneLog.create {
        set: {
            call_sid: event.call_sid
            caller: event.from
            rang_at: event.occurred_at
        }
    }
    return AcmeVoice.CallReply {
        spoken: "Thanks for calling."
        hang_up: noted_call.caller != ""
    }
}
```

A ringing call is answered `200` with `{"spoken":"Thanks for
calling.","hangUp":true}`.

#### Replies in XML

When a call rings, Twilio waits for TwiML, an XML document of instructions. For
a provider like that, the package says `reply_format: ReplyFormat.xml` in its
`webhooks:`. The reply is then sent as `text/xml`, made from the same kind of
type:

| In the type | In the XML |
|---|---|
| The reply type | The root element, named by its `wire_name:` (`"Response"` for TwiML), or its own name without one |
| A field with one value: text, a number, `true` or `false`, or an enum whose variants have no fields | An attribute |
| The field marked `wire: Wire.xml_text` | The element's text. At most one in an element, and never beside child elements |
| An object | A child element, named by its field |
| An enum whose variants have fields | A child element, named by the variant. A variant without fields is an empty one |
| A list | One child element for each item |
| `none` | Nothing |

Names are the provider's spellings. Elements come in the order the fields are
declared, and a list's in its own order. Every value is escaped, so nothing a
caller supplies can add an element.

```jadpo check project=l2d-twiml file=app.jadpo
use support

application {
    connections: {
        phone: {
            package: TwilioVoice.v2010
            domains: [support]
            credential: config.twilio_credential
            environment: config.twilio_environment
            webhooks: {
                secret: config.twilio_auth_token
                replies: {
                    incoming_call: support.answer_call
                }
            }
        }
    }
}
```

```jadpo check project=l2d-twiml file=config.jadpo hidden
config {
    twilio_auth_token: Text {
        secret: true
    }
    twilio_credential: Text {
        secret: true
    }
    twilio_environment: ProviderEnvironment
}
```

```jadpo check project=l2d-twiml file=shared/providers/twilio_voice/v2010/package.jadpo hidden
/// Twilio's calls, answered with TwiML.
package TwilioVoice.v2010 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=l2d-twiml file=shared/providers/twilio_voice/v2010/provider.jadpo
/// Twilio's API, whose calls wait for TwiML in the webhook's response.
provider {
    protocol: Protocol.form_http
    credential: CredentialScheme.basic
    hosts: {
        live: "https://api.twilio.com"
        sandbox: "https://api.twilio.com"
    }
    webhooks: {
        check: SignatureScheme.twilio
        event_id: "CallSid"
        event_type: "CallStatus"
        reply_format: ReplyFormat.xml
    }
}
```

```jadpo check project=l2d-twiml file=shared/providers/twilio_voice/v2010/types/voice_response.jadpo
/// TwiML: what Twilio does with a call, verb by verb.
public type VoiceResponse = Object {
    wire_name: "Response"
    verbs: List<Verb>
}
```

```jadpo check project=l2d-twiml file=shared/providers/twilio_voice/v2010/types/verb.jadpo
/// One TwiML verb.
public type Verb = Enum {
    say: {
        wire_name: "Say"
        words: Text {
            wire: Wire.xml_text
        }
        voice: Text?
        language: Text?
    }
    gather: {
        wire_name: "Gather"
        input: GatherInput
        timeout: Int?
        num_digits: Int? {
            wire_name: "numDigits"
        }
        prompts: List<GatherPrompt>
    }
    hangup: {
        wire_name: "Hangup"
    }
}
```

```jadpo check project=l2d-twiml file=shared/providers/twilio_voice/v2010/types/gather_prompt.jadpo
/// What a caller hears while `<Gather>` listens.
public type GatherPrompt = Enum {
    say: {
        wire_name: "Say"
        words: Text {
            wire: Wire.xml_text
        }
    }
    pause: {
        wire_name: "Pause"
        length: Int?
    }
}
```

```jadpo check project=l2d-twiml file=shared/providers/twilio_voice/v2010/types/gather_input.jadpo
/// What `<Gather>` listens for.
public type GatherInput = Enum {
    dtmf
    speech
    dtmf_or_speech: {
        wire_name: "speech dtmf"
    }
}
```

```jadpo check project=l2d-twiml file=shared/providers/twilio_voice/v2010/events/incoming_call.jadpo
/// A call is ringing, and waits for TwiML.
public type IncomingCall = Event {
    wire_name: "ringing"
    reply: VoiceResponse
    occurred_at: Instant
    call_sid: Text {
        wire_name: "CallSid"
    }
    from: Text {
        wire_name: "From"
    }
}
```

```jadpo check project=l2d-twiml file=domains/support/entities/answered_call.jadpo hidden
/// A call the desk answered.
entity AnsweredCall {
    id: Uuid
    call_sid: Text

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

```jadpo check project=l2d-twiml file=domains/support/actions/answer_call.jadpo migrate=initial
use shared/providers/twilio_voice

/// Asks a caller which desk they want.
action answer_call(event: TwilioVoice.IncomingCall) -> TwilioVoice.VoiceResponse {
    return TwilioVoice.VoiceResponse {
        verbs: [
            TwilioVoice.Verb.gather {
                input: TwilioVoice.GatherInput.dtmf_or_speech
                timeout: 3
                num_digits: 1
                prompts: [
                    TwilioVoice.GatherPrompt.say {
                        words: "Please press 1 or say sales for sales."
                    }
                ]
            }
        ]
    }
}
```

```jadpo check project=l2d-twiml file=domains/support/actions/answer_call.test.jadpo
use shared/providers/twilio_voice

test "a caller is asked which desk they want" {
    var reply: TwilioVoice.VoiceResponse = answer_call(
        TwilioVoice.IncomingCall {
            occurred_at: Instant("2026-12-01T09:00:00Z")
            call_sid: "CA100"
            from: "+447700900123"
        }
    )
    assert list.count(reply.verbs) == 1
}
```

A ringing call is answered `200` as `text/xml` with Twilio's own
`<Gather>` example, without the whitespace:

```xml
<?xml version="1.0" encoding="UTF-8"?><Response><Gather input="speech dtmf" timeout="3" numDigits="1"><Say>Please press 1 or say sales for sales.</Say></Gather></Response>
```

### Handshakes

Some providers check your address before they send to it. The package names the
handshake in `webhooks:` and Jadpo answers it, so you write nothing:

| `handshake:` | What the provider does |
|---|---|
| `WebhookHandshake.sns` | Sends a signed confirmation, which Jadpo confirms with AWS |
| `WebhookHandshake.slack` | Sends a signed challenge |
| `WebhookHandshake.microsoft_graph` | Sends a token, unsigned, to be sent back as plain text |

SNS's own messages are checked against a certificate Jadpo fetches from AWS
over HTTPS and keeps. A handshake with a signature scheme its provider doesn't
use is `package.provider_invalid`. [Webhook replies, handshakes and further
signature schemes](#webhook-replies-handshakes-and-further-signature-schemes)
has the details.

This package receives the messages of an SNS topic:


```jadpo check project=e77b-sns file=app.jadpo hidden
application {
    connections: {
        orders: {
            package: AcmeTopics.v1
            domains: [dispatch]
            credential: config.orders_key
            host: config.orders_address
            webhooks: {
                secret: config.orders_topic
            }
        }
    }
}
```

```jadpo check project=e77b-sns file=config.jadpo hidden
config {
    orders_address: Url
    orders_key: Text {
        secret: true
    }
    orders_topic: Text {
        secret: true
    }
}
```

```jadpo check project=e77b-sns file=domains/dispatch/entities/parcel.jadpo hidden
/// A parcel sent out.
entity Parcel {
    id: Uuid
    reference: Text

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

```jadpo check project=e77b-sns file=shared/providers/acme_topics/v1/package.jadpo hidden
/// Acme's order topic, on AWS SNS.
package AcmeTopics.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e77b-sns file=shared/providers/acme_topics/v1/provider.jadpo
/// AWS SNS, which signs each message with a certificate of AWS's own.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    webhooks: {
        check: SignatureScheme.sns
        event_id: "MessageId"
        event_type: "Message.type"
        handshake: WebhookHandshake.sns
    }
}
```

```jadpo check project=e77b-sns file=shared/providers/acme_topics/v1/types/shipment.jadpo hidden
/// An order that went out.
public type Shipment = Object {
    order_id: Text
}
```

```jadpo check project=e77b-sns file=shared/providers/acme_topics/v1/events/order_shipped.jadpo migrate=initial
/// An order was shipped.
public type OrderShipped = Event {
    wire_name: "order.shipped"
    occurred_at: Instant
    shipment: Shipment {
        wire_name: "Message"
    }
}
```

The connection's secret is the topic's ARN, the name AWS gives it. SNS's
`Message` holds JSON written as text. Jadpo reads the JSON inside, which is how
`event_type:` can be `Message.type`.

### Queues

Your app can read messages from a queue. This is the `receiving` capability,
the opposite of `publishing` ([Capabilities](#capabilities)). Say where each
message's type and id are, and which events it may be:

```jadpo fragment
// app.jadpo
receiving: {
    warehouse_queue: {
        type_at: "type"
        id_at: "message_id"
        events: [Warehouse.OrderShipped, Warehouse.StockLow]
    }
}
```

A queue with one kind of message lists one event, and no `type_at:`.

- **The events** come from another Jadpo app's generated package, or are your
  app's own, each with its `wire_name:`. An event here can't hold a `File`
  (`type.batch_input`), since a message could then name any file.
- **A message is acknowledged only once its event is saved.** Repeats are
  dropped, by message id.
- **A message whose type isn't listed** is held for an operator, never dropped.
- **A message that keeps failing** is held too, and left to the queue's
  dead-letter queue, a second queue for messages that couldn't be delivered.
  `jadpo deliveries` lists what is held.

[How queues are received](#how-queues-are-received) has the details.

#### Which queues you can read

| Queue | How |
|---|---|
| Amazon SQS, Google Pub/Sub pull | A package |
| AWS SNS, Google Pub/Sub push | They are webhooks, through a package with a handshake |
| Cloudflare Queues | `driver: Driver.cloudflare_queues` on Workers ([its driver](#the-cloudflare-queues-driver)); a package from a native server |
| Kafka | `driver: Driver.kafka`, native only ([its driver](#the-kafka-driver)) |
| A WebSocket that a device or another server holds open | `driver: Driver.websocket`, native only ([its driver](#the-websocket-driver)) |
| An MQTT broker, which most devices in houses and buildings publish to | `driver: Driver.mqtt`, native only ([its driver](#the-mqtt-driver)) |

A service with an HTTP API is a package. One that needs its own protocol, or a
platform's binding, is a driver built into Jadpo. The drivers can publish as
well as receive.

### Senders with no package

For a system that signs its webhooks but has no package, write your app's own
integration in `shared/providers/` ([The golden rule](#the-golden-rule)). A
partner you have an agreement with can instead be a `Service`, which calls an
ordinary route with a key ([Service
credentials](08-identity.md#service-credentials)).

## OAuth grants
<!-- topic: oauth-grants (was acting-for-each-user-oauth-grants, acting-for-a-user-at-another-service-oauth-grants) -->

Use a grant when your app acts at another service for each of its users or
organisations: a user's Google Calendar, an organisation's Xero, a team's
Slack. Each owner connects their own account, and your app calls the service
with their permission.

It isn't a way to sign in. Signing in proves to your app who someone is; a
grant lets your app act somewhere else.

```jadpo fragment
// app.jadpo
calendar: {
    package: GoogleCalendar.v3
    domains: [scheduling]
    credential: OAuthGrant {
        owner: User
        client_id: config.google_client_id
        client_secret: config.google_client_secret
        scopes: ["calendar.events"]
        return_to: "/settings/integrations"
    }
}

// domains/scheduling/actions/add_to_calendar.jadpo
attempt calendar.events.insert(event, on_behalf_of: booking.organiser_id) {
    grant_missing: CalendarNotConnected
    grant_revoked: CalendarNotConnected
}
```

### The grant is the connection's credential

In place of a key, the connection's `credential:` is an `OAuthGrant`:

| Key | What it is |
|---|---|
| `owner:` | The entity whose records connect: `User`, or any other, such as `Organisation` |
| `client_id:` | The `Text` setting with the id the provider gave your app |
| `client_secret:` | The secret setting with its secret |
| `scopes:` | What the consent page asks the owner for: at least one, spelled as the provider spells it |
| `return_to:` | The path on your own site the person comes back to |

A grant belongs to its owner's record, not to a session. So it works from
subscribers and schedules, long after the person has signed out.

The package describes the provider's side. `oauth:` in `provider.jadpo` has
three HTTPS addresses: `authorize:`, where the owner gives consent, `token:`,
where Jadpo gets tokens, and `revoke:`, if the provider has one. The credential
is `CredentialScheme.bearer`, and every operation says which scope it needs
with `scope:`.

Here each user connects their own Google Calendar:

```jadpo check project=oauth-calendar file=app.jadpo
use accounts/entities { User }

application {
    connections: {
        calendar: {
            package: GoogleCalendar.v3
            domains: [accounts]
            environment: config.calendar_environment
            credential: OAuthGrant {
                owner: User
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: ["https://www.googleapis.com/auth/calendar.events"]
                return_to: "/settings/integrations"
            }
        }
    }
    grants: {
        encryption_key: config.grant_encryption_key
    }
}

principal {
    user: {
        subject: User.email
    }
}
```

The package gives Google's addresses. The `access_type=offline` in the first
asks Google for a token that can be renewed:

```jadpo check project=oauth-calendar file=shared/providers/google_calendar/v3/provider.jadpo
/// Google Calendar's API, which each user connects their own calendar to.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://www.googleapis.com"
        sandbox: "https://www.googleapis.com"
    }
    credential: CredentialScheme.bearer
    oauth: {
        authorize: "https://accounts.google.com/o/oauth2/v2/auth?access_type=offline"
        token: "https://oauth2.googleapis.com/token"
        revoke: "https://oauth2.googleapis.com/revoke"
    }
}
```

Its one operation names the scope it needs:

```jadpo check project=oauth-calendar file=shared/providers/google_calendar/v3/resources/events.jadpo
public resource events {
    insert: {
        method: HttpMethod.post
        path: "/calendar/v3/calendars/primary/events"
        input: NewEvent
        output: AddedEvent
        changes: true
        scope: "https://www.googleapis.com/auth/calendar.events"
        source: PackageSource.written
    }
}
```

```jadpo check project=oauth-calendar file=config.jadpo hidden
config {
    calendar_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
    google_client_id: Text {
        test: "1077-bookings.apps.googleusercontent.com"
    }
    google_client_secret: Text {
        secret: true
    }
    grant_encryption_key: SigningKey
    site: Url {
        test: "https://bookings.example"
    }
}
```

```jadpo check project=oauth-calendar file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "bookings_session"
        origin: config.site
    }
}
```

```jadpo check project=oauth-calendar file=domains/accounts/entities/user.jadpo hidden
entity User {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
        update: [id]
    }
}
```

```jadpo check project=oauth-calendar file=domains/accounts/failures/not_signed_up.jadpo hidden
/// The caller has no account.
type NotSignedUp = Failure {
    kind: FailureKind.not_found
}
```

```jadpo check project=oauth-calendar file=domains/accounts/types/account_view.jadpo hidden
use accounts/entities { User }

type AccountView = Output {
    pick: [User.id, User.email]
}
```

```jadpo check project=oauth-calendar file=domains/accounts/queries/me.jadpo hidden
use accounts/entities { User }
use accounts/types { AccountView }
use accounts/failures { NotSignedUp }

/// The signed-in user's account.
query me(user: Principal.user) fails NotSignedUp -> AccountView {
    from: User
    where: User.id == user.id
    missing: NotSignedUp
}
```

```jadpo check project=oauth-calendar file=domains/accounts/routes/account.jadpo hidden
use accounts/types { AccountView }
use accounts/queries { me }

/// The signed-in user's own account.
routes Account {
    prefix: /account
    GET / {
        output: AccountView
        run: me(current_principal.user)
    }
}
```

```jadpo check project=oauth-calendar file=shared/providers/google_calendar/v3/package.jadpo hidden
/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=oauth-calendar file=shared/providers/google_calendar/v3/types/new_event.jadpo hidden
/// An event to add to the user's calendar.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
```

```jadpo check project=oauth-calendar file=shared/providers/google_calendar/v3/types/added_event.jadpo hidden migrate=initial
/// The event the calendar added.
public type AddedEvent = Object {
    id: Text
}
```

```jadpo check project=oauth-calendar file=network.jadpo_record hidden
// Generated by Jadpo from the hosts the app can reach; update it with `jadpo records update`, never by hand.
record network 1

connection calendar
    for GoogleCalendar.v3
    host https://oauth2.googleapis.com
    host https://www.googleapis.com
```

`User`'s policy has `update: [id]`, which lets each user connect and disconnect
only their own calendar. The app's API record lists the five routes the
connection adds:


```jadpo check project=oauth-calendar file=api/main.jadpo_record
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

api main
    authentication browser_session

GET /account
    caller user
    output AccountView
    status 200
    fails not_signed_up

GET /connections/calendar/callback
    generated grant callback
    authentication none
    redirect return_to
    status 303

POST /connections/calendar/complete
    generated grant complete
    caller user
    input GrantCompletion (body)
    status 204

POST /connections/calendar/disconnect
    generated grant disconnect
    caller user
    input GrantOwner (body)
    status 204

POST /connections/calendar/start
    generated grant start
    caller user
    input GrantOwner (body)
    output GrantAddress
    status 200

GET /connections/calendar/status
    generated grant status
    caller user
    input GrantOwner (query)
    output GrantStatus
    status 200

GET /openapi.json
    generated openapi
    status 200

output AccountView
    email: Email
    id: Uuid

output GrantAddress
    address: Url

input GrantCompletion
    completion: Text

input GrantOwner
    owner: Uuid

output GrantStatus
    connected: Bool
    connected_at: Instant?
    scopes: List<Text>

failure not_signed_up
    status 404
```

The network record lists the provider's token address beside its API, since
your app calls both. The consent address isn't there, because the person's
browser goes to it and your app doesn't.

### Connecting

Jadpo adds the routes, and your frontend has the pages. To connect an account:

1. **Your frontend calls `POST /connections/<name>/start`,** as the signed-in
   person, with `{ "owner": "<id>" }`: the record whose grant it is. The answer
   is `{ "address": "<consent address>" }`.
2. **It sends the person to that address,** where they say yes or no.
3. **The provider sends them back** to `GET /connections/<name>/callback`.
   Jadpo stores the grant, and redirects to your `return_to:`.

If it didn't work, the redirect says why:

| `return_to` with | Means |
|---|---|
| `?error=grant_declined` | The owner said no |
| `?error=grant_other_browser` | They came back in a different browser from the one that started |
| `?error=grant_failed` | Anything else: a consent that is unknown, used or expired, a code the provider refused, or a provider that couldn't be reached |

The routes are in `jadpo routes`, OpenAPI and the API record, marked generated
([Generated routes](07-http.md#generated-routes)). They are in the first API
that takes browser sessions, and the provider sends the person back to that
API's `origin:`. The start always needs a signed-in caller, so it can't have
`authentication: RouteAuthentication.none`.

#### Only the person who started can finish

If one person starts and another follows the address, nothing is connected.

- **Started in a browser:** the start sets a cookie, and only a browser that
  brings it back can finish. The start must also be less than ten minutes old,
  from a session that hasn't ended.
- **Started with an API token,** or any other credential: the callback stores
  nothing. It redirects to `return_to?completion=<code>`, and the client posts
  `{ "completion": "<code>" }` to `POST /connections/<name>/complete` with the
  same credential. The code works once, for five minutes. The answer is `204`,
  or `403 grant_failed` when the code is unknown, used or expired, comes from
  another caller or another token, or the provider won't accept it.

Connecting again replaces the owner's grant.

#### What Jadpo does underneath

This follows RFC 6749 and RFC 7636.

- **The consent address** asks for `response_type=code`, with your client id,
  the callback, the scopes, a random `state` and a PKCE challenge (`S256`). It
  never has the client secret.
- **The cookie** is `__Host-<cookie>_grant`, named after the browser session's
  `cookie:`. It is `HttpOnly`, `Secure` and `SameSite=Lax`, and lasts ten
  minutes. A browser that already has one keeps it, so two connections started
  at once both work.
- **Each `state` works once.** The code is exchanged at `token:` once, and your
  app proves who it is with HTTP Basic (RFC 6749 §2.3.1).
- **Random values are 32 bytes,** and only their digests are stored. The PKCE
  verifier and the provider's code are stored encrypted.
- **The redirect to your site sends no `Referer`,** since the callback's
  address had the code in it.

### Where grants are kept

Grants are kept in the owner entity's database, with their tokens encrypted. So
a connection that uses one needs three things:

- a database;
- the browser session's `origin:`;
- a key: `application { grants: { encryption_key: config.grant_encryption_key }
  }`, a `SigningKey` setting that is a secret. Without it, the error is
  `connection.key_missing`.

Change the key as you would a `signing_key:`. The current value encrypts, and
its `_PREVIOUS` value can still be read ([Signing
keys](10-configuration-and-time.md#signing-keys),
[Secrets](10-configuration-and-time.md#secrets)).

No code can read a grant's tokens. Each is tied to its connection and its
owner, so one copied to another row can't be opened.

### Calling with a grant

Every call says whose grant it uses, with `on_behalf_of:` and the id of an
owner that the action has loaded or been given. The owner doesn't have to be
the caller: a schedule acting for an organisation names the organisation.

Two things can go wrong with any such call, and its `attempt` maps them to
failures of your own. `grant_missing` means the owner hasn't connected, and
`grant_revoked` means the provider no longer accepts the grant. One you don't
map is a fault.

Here a team has connected its calendar, and a schedule adds the stand-up to it
each morning:

`domains/teams/actions/add_standup.jadpo`:

```jadpo check project=grant-calls file=domains/teams/actions/add_standup.jadpo
use app { calendar }
use teams/entities { Team }
use teams/failures { CalendarNotConnected }
use shared/providers/google_calendar

/// Adds tomorrow's stand-up to the team's calendar, through its grant.
action add_standup(team_id: Team.id) fails CalendarNotConnected -> GoogleCalendar.AddedEvent {
    var event: GoogleCalendar.NewEvent = GoogleCalendar.NewEvent {
        summary: "Stand-up"
    }
    return attempt calendar.events.insert(event, on_behalf_of: team_id) {
        grant_missing: CalendarNotConnected
        grant_revoked: CalendarNotConnected
    }
}
```

`domains/teams/schedules/standups.jadpo`:

```jadpo check project=grant-calls file=domains/teams/schedules/standups.jadpo
use teams/actions { book_platform_standup }

/// Books the platform team's stand-up each morning.
schedule standups {
    every: 1d
    run: book_platform_standup()
}
```

```jadpo check project=grant-calls file=app.jadpo hidden
use teams/entities { Member, Team }

application {
    connections: {
        calendar: {
            package: GoogleCalendar.v3
            domains: [teams]
            environment: config.calendar_environment
            credential: OAuthGrant {
                owner: Team
                client_id: config.google_client_id
                client_secret: config.google_client_secret
                scopes: ["calendar.events"]
                return_to: "/settings/integrations"
            }
        }
    }
    grants: {
        encryption_key: config.grant_encryption_key
    }
}

principal {
    user: {
        subject: Member.email
    }
}
```

```jadpo check project=grant-calls file=config.jadpo hidden
config {
    calendar_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
    google_client_id: Text {
        test: "1077-standups.apps.googleusercontent.com"
    }
    google_client_secret: Text {
        secret: true
    }
    grant_encryption_key: SigningKey
    site: Url {
        test: "https://standups.example"
    }
}
```

```jadpo check project=grant-calls file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "standups_session"
        origin: config.site
    }
}
```

```jadpo check project=grant-calls file=domains/teams/entities/member.jadpo hidden
entity Member {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
        update: [id]
    }
}
```

```jadpo check project=grant-calls file=domains/teams/types/team_name.jadpo hidden
/// What a team is called.
type TeamName = Text {
    max_length: 80
}
```

```jadpo check project=grant-calls file=domains/teams/entities/team.jadpo hidden
use teams/types { TeamName }

entity Team {
    id: Uuid
    name: TeamName {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [Access.system]
        update: [Access.system]
    }
}
```

```jadpo check project=grant-calls file=domains/teams/failures/calendar_not_connected.jadpo hidden
/// The team hasn't connected its calendar, or has to connect it again.
type CalendarNotConnected = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=grant-calls file=domains/teams/failures/team_not_found.jadpo hidden
/// No team has that name.
type TeamNotFound = Failure {
    kind: FailureKind.not_found
}
```

```jadpo check project=grant-calls file=domains/teams/queries/team_named.jadpo hidden
use teams/entities { Team }
use teams/types { TeamName }
use teams/failures { TeamNotFound }

/// The team with this name.
query team_named(name: TeamName) fails TeamNotFound -> Team {
    from: Team
    where: Team.name == name
    missing: TeamNotFound
}
```

```jadpo check project=grant-calls file=domains/teams/actions/book_platform_standup.jadpo hidden
use teams/entities { Team }
use teams/failures { CalendarNotConnected, TeamNotFound }
use teams/actions { add_standup }
use teams/queries { team_named }

/// Books the platform team's stand-up, for the schedule.
action book_platform_standup() fails CalendarNotConnected, TeamNotFound -> Unit {
    var team: Team = attempt team_named("Platform")
    attempt add_standup(team.id)
}
```

```jadpo check project=grant-calls file=shared/providers/google_calendar/v3/package.jadpo hidden
/// Google Calendar's API, written from its documentation.
package GoogleCalendar.v3 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=grant-calls file=shared/providers/google_calendar/v3/provider.jadpo hidden
/// Google Calendar's API, which each team connects its calendar to.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://www.googleapis.com"
        sandbox: "https://www.googleapis.com"
    }
    credential: CredentialScheme.bearer
    oauth: {
        authorize: "https://accounts.google.com/o/oauth2/v2/auth?access_type=offline"
        token: "https://oauth2.googleapis.com/token"
        revoke: "https://oauth2.googleapis.com/revoke"
    }
}
```

```jadpo check project=grant-calls file=shared/providers/google_calendar/v3/resources/events.jadpo hidden
public resource events {
    insert: {
        method: HttpMethod.post
        path: "/calendar/v3/calendars/primary/events"
        input: NewEvent
        output: AddedEvent
        changes: true
        scope: "calendar.events"
        source: PackageSource.written
    }
}
```

```jadpo check project=grant-calls file=shared/providers/google_calendar/v3/types/new_event.jadpo hidden
/// An event to add to the team's calendar.
public type NewEvent = Object {
    summary: Text {
        personal: none
    }
}
```

```jadpo check project=grant-calls file=shared/providers/google_calendar/v3/types/added_event.jadpo hidden migrate=initial
/// The event the calendar added.
public type AddedEvent = Object {
    id: Text
}
```

**Tokens are renewed for you.** Jadpo renews one that expires within a minute
before it makes the call. If the provider refuses a token with `401`, Jadpo
renews it and sends the call once more. Calls that need a new token at the same
moment renew it once and share it.

**A grant can stop working,** because the owner withdrew it or it can't be
renewed. Then Jadpo deletes it, revokes it at the provider where it can, and
publishes `GrantRevoked`, so you can ask the owner to connect again. That call
fails with `grant_revoked`, and later ones with `grant_missing`.

| Event | Fields | When |
|---|---|---|
| `GrantRevoked` | `connection: Text`, the connection's name; `owner_id: Uuid`, the owner's `id` | A grant its provider no longer honours was ended |

```jadpo fragment
/// Asks each team whose calendar grant was revoked to connect again.
subscriber reconnections {
    on: GrantRevoked
    run: ask_to_reconnect(event)
}
```

A token is sent only to its connection's own address, and never after a
redirect. It is never in a log, a trace, `jadpo watch`, an error or a test's
`.requests`.

`jadpo check` reports a call whose scope the connection doesn't ask for
([`connection.scope_not_requested`](../errors/connection.scope_not_requested.md)),
and one that doesn't name its owner
([`connection.on_behalf_of_missing`](../errors/connection.on_behalf_of_missing.md)).

### Who may connect

Whoever may `update` the owner's record, by its [policy](09-policy.md), may
connect and disconnect it. So a user connects their own account, and an
organisation's grant needs whatever lets the caller update the organisation.
Anyone else gets `403 not_permitted`, as they do for a record that isn't there.

### Disconnecting

Call `POST /connections/<name>/disconnect` with `{ "owner": "<id>" }`, or
`calendar.disconnect(on_behalf_of: owner_id)` in an action. The route answers
`204` whether or not there was a grant.

Jadpo deletes the grant, and revokes it at the provider where the package has
`revoke:` (RFC 7009). If the provider doesn't accept that, Jadpo tries again up
to twenty times, waiting longer each time, up to six hours.

**Deleting the owner's record does the same.** So does erasing a person or a
record ([Erasure](15-personal-data.md#erasure)), a record removed by its
retention or its lifecycle's `purge:`, and one deleted by a cascade. Deleting
an organisation whose teams go with it ends the organisation's grants and every
team's. A lifecycle's `delete` transition keeps the record, so its grants stay
until it is purged.

### Whether an owner is connected

So that your frontend can show "Connected" or a button, each grant connection
has `GET /connections/<name>/status?owner=<id>`:

```json
{ "connected": true, "scopes": ["calendar.events"], "connected_at": "2026-10-19T09:00:00Z" }
```

- `scopes` are the ones the provider granted, in its order.
- `connected_at` is when the owner last gave consent.

An owner with no grant gets `200` too, with `connected: false`, no scopes and
`connected_at: null`. The route needs a signed-in caller who may `read` the
owner's record. Otherwise, or if there is no such record, it answers `403
not_permitted`. Nothing about the token is in the answer, not even when it
expires.

### In development and tests

Calls are faked by default, and need a fake grant, which works only with faked
calls:

- **In `jadpo dev`,** `jadpo dev grants add <connection> --owner <id>` makes
  one ([Fake OAuth grants](17-debugging-and-review.md#fake-oauth-grants)).
- **In a test,** `grants:` gives them to the fixtures' records ([OAuth grants
  in tests](13-testing.md#oauth-grants-in-tests)).

### Later

Not available yet, and added when an app needs them: several accounts for one
owner, scopes added after connecting, provider notifications for each grant,
and GitHub App installation tokens.

> Walking a provider's list through a grant with `batches.each` isn't built
> yet, and nor is acting as an OAuth provider
> ([What is built](#what-is-built)).

## Packages from other Jadpo apps
<!-- topic: packages-from-other-jadpo-apps -->

Your app can call another Jadpo app's API, and hear its events, through a
package made from that app's OpenAPI document. The package is exact, so you
correct nothing by hand.

### What the document carries

A Jadpo app serves its OpenAPI document at `<prefix>/openapi.json` by default.
It has `x-jadpo` fields for what plain OpenAPI can't say, and other tools
ignore them ([OpenAPI](07-http.md#openapi)):

| Field | Says |
|---|---|
| `x-jadpo-changes` | The operation changes something |
| `x-jadpo-idempotency` | How it takes an idempotency key |
| `x-jadpo-failure` | Each failure's `code` and `kind` |
| `x-jadpo-constraints` | A type's limits |
| `x-jadpo-events` | The events the app publishes, and how it signs them |

A provider that isn't a Jadpo app is imported from its plain OpenAPI, and you
fill in the rest.

### Getting the package

Give `jadpo package add` the other app's folder, or its address:

```text
$ jadpo package add ../depot
✓ Added Depot.v1 1.0.0
    folder  packages/depot/v1
    source  app ../depot
    read    exactly, from its x-jadpo fields
    events  1, signed as Standard Webhooks

✓ package added  Depot.v1 1.0.0 · 1 operation · 2 types · 1 event

→ jadpo package show depot  shows what it offers
```

- **From a folder,** it reads the app's code as it stands, and writes nothing
  there. The app must pass `jadpo check`.
- **From an address,** such as `https://api.depot.example`, it reads
  `<address>/openapi.json`, or the address itself when that ends in `.json`. It
  uses HTTPS, or HTTP only to this machine, never follows a redirect, and reads
  at most 8 MB. If the document needs a sign-in, put a key the other app issued
  ([Service credentials](08-identity.md#service-credentials)) in
  `JADPO_PACKAGE_KEY`.
- **From git,** as for any private package, when the other app is in another
  repository.
- **An app with several APIs** needs `--api <name>`.

The package is named after the app, with `v1`: `Depot.v1`. `--as Parcels.v1`
names it something else. It starts at version 1.0.0, and is checked, installed
in `packages/<name>/<version>/` and locked like any other ([Installing
safely](#installing-safely)). Its line in the lock has the source `app`:
`package Depot.v1 version 1.0.0 app ../depot digest sha256:…`.

- **Its licence is `Licence.proprietary`,** which is allowed for a package made
  from another app.
- **Its fields count as ones that may hold personal data,** because the
  document doesn't say which do ([What a package
  sends](15-personal-data.md#what-a-package-sends)).
- **A folder or address that can't be read** is `install.fetch_failed`, and so
  is an app that doesn't check or has no routes.
- **A document with no `x-jadpo` fields is refused** (`cli.package_arguments`).
  For another company's API, download its document and run `jadpo package
  import openapi`, which makes your app's own integration, where you can
  correct what it leaves out.

### Receiving its events

The package has the events the other app publishes, so your app hears them like
any provider's webhooks ([Webhooks as events](#webhooks-as-events)).

Here a shop hears of each parcel that the depot from [Publishing events
outward](12-jobs-and-events.md#publishing-events-outward) ships. Both apps hold
the same webhook secret, and the depot posts to the shop's `POST
/webhooks/depot`:

`app.jadpo`:

```jadpo check project=app-events file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        depot: {
            package: Depot.v1
            domains: [orders]
            host: config.depot_url
            webhooks: {
                secret: config.depot_webhook_secret
            }
        }
    }
}
```

```jadpo check project=app-events file=config.jadpo hidden
config {
    database_url: PostgresUrl
    /// Where the depot's API is.
    depot_url: Url
    /// What the depot signs each announcement with.
    depot_webhook_secret: Text {
        secret: true
    }
}
```

`jadpo package add` wrote the rest of the package. This file says how the depot
signs its webhooks, and where in each body, `{"id": …, "type":
"parcel.shipped", "data": {…}}`, the id and type are:

`packages/depot/v1/provider.jadpo`:

```jadpo check project=app-events file=packages/depot/v1/provider.jadpo
/// How depot is reached and called.
provider {
    protocol: Protocol.json_http
    idempotency: {
        header: "Idempotency-Key"
        window: 1d
        max_length: 255
        in_use: "conflict"
        reused: "idempotency_key_reused"
    }
    error_code: "error.code"
    webhooks: {
        check: SignatureScheme.standard_webhooks
        event_id: "id"
        event_type: "type"
    }
    imported: {
        file: "../depot"
        digest: "sha256:c1b6fc42035dfc8d448850cf5ce69f8dfd6b14fdeb21d9d61a9cdfacad55f193"
    }
}
```

Each event is a `public` type. Its `wire_name:` is the name the depot uses
outside, its `data` is the payload, and `occurred_at` is when the depot signed
it:

`packages/depot/v1/events/parcel_shipped.jadpo`:

```jadpo check project=app-events file=packages/depot/v1/events/parcel_shipped.jadpo
/// A parcel left the depot.
public type ParcelShipped = Event {
    wire_name: "parcel.shipped"
    occurred_at: Instant
    data: ParcelShippedData
}
```

```jadpo check project=app-events file=packages/depot/v1/types/parcel_shipped_data.jadpo hidden
/// What a `ParcelShipped` event carries.
public type ParcelShippedData = Object {
    shipped_at: Instant
    tracking_code: Text {
        min_length: 1
        max_length: 20
    }
}
```

```jadpo check project=app-events file=packages/depot/v1/package.jadpo hidden
/// depot, imported from its OpenAPI document.
package Depot.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=app-events file=packages/depot/v1/resources/parcels.jadpo hidden
/// The depot's parcels.
public resource parcels {
    /// Ships a parcel, and announces it.
    create: {
        method: HttpMethod.post
        path: "/parcels"
        input: ShipRequest
        changes: true
        idempotent: true
        source: PackageSource.imported
    }
}
```

```jadpo check project=app-events file=packages/depot/v1/types/ship_request.jadpo hidden
/// A parcel to ship.
public type ShipRequest = Object {
    tracking_code: Text {
        min_length: 1
        max_length: 20
    }
}
```

```jadpo check project=app-events file=packages/depot/v1/surface.jadpo_record hidden
// Generated by Jadpo from this package's code; update it with `jadpo package check`, never by hand.
record surface 1

package Depot.v1
    /// depot, imported from its OpenAPI document.
    file package.jadpo
    kind provider
    version 1.0.0
    licence proprietary
    jadpo 1.0

provider
    /// How depot is reached and called.
    file provider.jadpo
    protocol json_http
    idempotency header Idempotency-Key
    idempotency window 1d

operation parcels.create
    /// Ships a parcel, and announces it.
    file resources/parcels.jadpo
    request POST /parcels
    input ShipRequest
    changes
    idempotent
    source imported

type ParcelShippedData = Object
    /// What a `ParcelShipped` event carries.
    file types/parcel_shipped_data.jadpo
    shipped_at: Instant
    tracking_code: Text { min_length: 1, max_length: 20 }

type ShipRequest = Object
    /// A parcel to ship.
    file types/ship_request.jadpo
    tracking_code: Text { min_length: 1, max_length: 20 }
```

```jadpo check project=app-events file=jadpo.lock hidden
// Generated by Jadpo from the installed packages; update it with `jadpo package add`, `update` or `remove`, never by hand.
record lock 1

package Depot.v1 version 1.0.0 app ../depot digest sha256:7c021052f534214fe2ce34e9d5939504790a820732216a2ad0aeb0fb585fce7a
```

The shop's subscriber hears it like any of its own events:

`domains/orders/subscribers/parcel_shipped.jadpo`:

```jadpo check project=app-events file=domains/orders/subscribers/parcel_shipped.jadpo
use orders/actions { keep_shipped_parcel }
use packages/depot

/// Keeps each parcel the depot ships.
subscriber parcel_shipped {
    on: Depot.ParcelShipped
    run: keep_shipped_parcel(event)
}
```

```jadpo check project=app-events file=domains/orders/entities/shipped_parcel.jadpo hidden
/// A parcel the depot says it shipped.
entity ShippedParcel {
    id: Uuid
    tracking_code: Text {
        max_length: 20
    }
    shipped_at: Instant

    policy: {
        create: [Access.system]
        read: [Access.public]
    }
}
```

```jadpo check project=app-events file=domains/orders/actions/keep_shipped_parcel.jadpo hidden migrate=initial
use orders/entities { ShippedParcel }
use packages/depot

/// Keeps a parcel the depot says it shipped.
action keep_shipped_parcel(event: Depot.ParcelShipped) -> ShippedParcel {
    return ShippedParcel.create {
        set: {
            tracking_code: event.data.tracking_code
            shipped_at: event.data.shipped_at
        }
    }
}
```

### Connecting to it

The package has no fixed address, so the connection gives `host:`. Its
credential is a service key ([Service
credentials](08-identity.md#service-credentials)):

```jadpo fragment
// app.jadpo
orders: {
    package: Orders.v1
    domains: [fulfilment]
    host: config.orders_url
    credential: config.orders_service_key
}
```

When they run, the two apps meet only over HTTP.

### When the other app changes

Run `jadpo package update depot`. It reads the depot's API again, from the
folder or address in the lock, and makes the package again. What changed
decides the version, by the same rules as the depot's own `jadpo check`
([Breaking changes](07-http.md#breaking-changes)):

| The change | The new version |
|---|---|
| None | The package is up to date |
| Descriptions only | The next patch |
| An addition, such as a new route or an optional field | The next minor version, `1.1.0`, in place of the old one |
| A breaking change | A new major version, `Depot.v2`, installed beside `Depot.v1` while you move your calls ([Two versions side by side](#two-versions-side-by-side-lazy-loading-and-the-package-cache)) |

A breaking change must also have been accepted in the depot ([The public API
record](07-http.md#the-public-api-record)).

#### A breaking change, step by step

The shop calls the depot like this:

`domains/orders/actions/send_parcel.jadpo`:

```jadpo check project=app-events file=domains/orders/actions/send_parcel.jadpo
use app { depot }
use packages/depot

/// Asks the depot to ship a parcel.
action send_parcel(request: Depot.ShipRequest) -> Unit {
    depot.parcels.create(request)
}
```

Then the depot's `ShipRequest` gains a field that callers must send:

```jadpo fragment
// ../depot/domains/shipping/types/ship_request.jadpo
type ShipRequest = Input {
    tracking_code: TrackingCode
    /// How heavy the parcel is, in grams.
    weight_grams: Int {
        min: 1
    }
}
```

The update lists each break, and each of the shop's calls it breaks:

```text
$ jadpo package update depot
✓ Added Depot.v2 2.0.0 beside Depot.v1
    folder  packages/depot/v2
    source  app ../depot
    read    exactly, from its x-jadpo fields

  Breaks since Depot.v1 1.0.0
    + ShipRequest.weight_grams  callers must send it

  Calls to move to Depot.v2
    ~ depot.parcels.create      domains/orders/actions/send_parcel.jadpo:6

✓ package added  Depot.v2 2.0.0 · 1 break · 1 call to move

→ jadpo check  lists what to move to Depot.v2
```

While both are installed, write the version in every name, as in
`Depot.v2.ShipRequest`. Point the connection's `package:` at `Depot.v2`, move
each call, then run `jadpo package remove Depot.v1`. `update --plan` shows all
this and changes nothing.

#### Finding out

**In the calling app,** `jadpo check` alerts you when a package made from a
folder is out of date:

```text
▲ alert  `Depot.v1` 1.0.0 is out of date: `../depot`'s API has changed
  since it was made, and `jadpo package update depot` makes it again
```

It is only an alert, because the installed package still compiles. A package
made from an address isn't compared, since `jadpo check` never goes online.
Neither is an older major version kept beside a newer one.

**In the called app,** when both are in one git repository, `jadpo check` names
each call in the other apps that a change breaks, before it merges
([`install.call_broken`](../errors/install.call_broken.md)). This is the
depot's check:

```text
✗ error  This change breaks `../shop`'s call to `parcels.create`
  --> ../shop/domains/orders/actions/send_parcel.jadpo:6:5
   │
 6 │     depot.parcels.create(request)
   │     ^^^^^^^^^^^^^^^^^^^^ through Depot.v1 1.0.0
  reason  `../shop` calls it through the package it made from this app's API,
          and callers must now send `ShipRequest.weight_grams`.
  next    Keep the API as it was, or run `jadpo package update depot` in
          `../shop` and move this call to the new major version it adds, in
          this change (agent)
  rule    install.call_broken
```

To clear it, update the shop's package in the same change and move its call.
Only calls are named. A subscriber to an event whose payload breaks finds out
when its package is made again.

## Capabilities
<!-- topic: capabilities -->

A **capability** is a job Jadpo does itself, such as storing files or sending
email, through a connection you choose. Your code uses the capability, never
the provider. So changing provider changes `app.jadpo`, and nothing in your
domains.

Here an app sends email through a mail server:

`app.jadpo`:

```jadpo check project=capabilities-email file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        mail: {
            driver: Driver.smtp
            host: config.smtp_host
            credential: {
                username: config.smtp_username
                password: config.smtp_password
            }
        }
    }
    events: {
        store: main
    }
    email: {
        connection: mail
        from: config.mail_sender
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

`config.jadpo`:

```jadpo check project=capabilities-email file=config.jadpo
config {
    database_url: PostgresUrl
    mail_sender: Email
    smtp_host: Hostname
    smtp_password: Text {
        secret: true
    }
    smtp_username: Text
}
```

`domains/shop/types/customer_name.jadpo`:

```jadpo check project=capabilities-email file=domains/shop/types/customer_name.jadpo
/// A customer's name.
type CustomerName = Text {
    max_length: 100
}
```

`domains/shop/emails/welcome_email.jadpo`:

```jadpo check project=capabilities-email file=domains/shop/emails/welcome_email.jadpo
use shop/types { CustomerName }

/// Sent to welcome a new customer.
type WelcomeEmail = EmailMessage {
    name: CustomerName
}
```

Its two templates sit beside it, and its subject line is in the language file:

`domains/shop/emails/welcome_email.html`:

```jadpo check project=capabilities-email file=domains/shop/emails/welcome_email.html
<p>Welcome, {{ name }}.</p>
```

`domains/shop/emails/welcome_email.txt`:

```jadpo check project=capabilities-email file=domains/shop/emails/welcome_email.txt
Welcome, {{ name }}.
```

`domains/shop/translations/en_gb.jadpo`:

```jadpo check project=capabilities-email file=domains/shop/translations/en_gb.jadpo
translations {
    welcome_email: "Welcome, {name}"
}
```

`domains/shop/actions/welcome.jadpo`:

```jadpo check project=capabilities-email file=domains/shop/actions/welcome.jadpo migrate=initial
use shop/types { CustomerName }
use shop/emails { WelcomeEmail }

/// Welcomes a new customer by email.
action welcome(address: Email, name: CustomerName) {
    emit WelcomeEmail {
        to: address
        locale: Locale.en_gb
        name: name
    }
}
```

| Line | What it does |
|---|---|
| `driver: Driver.smtp` | The connection to a mail server, built into Jadpo |
| `store: main` | The database that holds an email until it has gone |
| `connection: mail` | The one place that says email goes through `mail` |
| `type WelcomeEmail = EmailMessage` | An email of the app's own, with one field of its own |
| `emit WelcomeEmail {` | Sends it. Nothing here names the mail server |

### The capabilities

Jadpo has a fixed list. A connection that fills a capability does all of it, so
there is no partial support to check for.

| Capability | Code uses | Built-in drivers | Packages |
|---|---|---|---|
| `database` | Entities ([Entities, stores and migrations](05-data.md)) | PostgreSQL; D1 later | No |
| `cache` | `caches:` ([Caches](05-data.md#caches)) | Redis (Upstash, Valkey and ElastiCache through it, on Workers too); in memory, a warning in production and an error on Workers | No |
| `files` | `File` fields, `store.read` and `store.put` ([Files](16-built-in-services.md#files)) | Disk, native only, one server; S3 (R2, B2, MinIO and the rest through its settings) | Only one that does the whole job |
| `email` | `type X = EmailMessage`, emitted, and Jadpo's own emails ([Email](16-built-in-services.md#email)) | SMTP; the local inbox | Yes |
| `publishing` | Chosen public events sent outward after commit; outgoing webhooks | `Driver.webhook`, one address; Kafka and WebSockets, natively; Cloudflare Queues on Workers; the local log in development and tests | Yes (SQS, Pub/Sub, Cloudflare Queues' HTTP API) |
| `receiving` | Queue messages arriving as events | Cloudflare Queues on Workers; Kafka and WebSockets, natively | Yes (SQS, Pub/Sub pull) |
| `schedules` | `schedule` ([Schedules](12-jobs-and-events.md#schedules)) | Timer; Cloudflare cron; external tick | No |
| `search` | `search:` on an entity ([Search](16-built-in-services.md#search)) | PostgreSQL full-text search, the default | Yes (hosted engines) |
| `bot_check` | `bot_check: true` on a route or generated feature ([Bot protection](16-built-in-services.md#bot-protection)) | A local driver passing every check in development and tests | Yes (Turnstile, hCaptcha, reCAPTCHA) |
| `documents` | `type X = Document` rendered to HTML or PDF ([Documents](16-built-in-services.md#documents)) | None: tests fake it | Yes (Gotenberg as a service, DocRaptor, PDFShift) |
| `scanning` | Uploads scanned before they can be attached ([Built-in services](16-built-in-services.md)) | None | Yes (a ClamAV service, a scanning API); built when an app needs it |
| `ai` | Prompts and `ai.generate`, embeddings ([AI](21-ai.md)) | OpenAI-compatible servers, for local models | Yes (`provides/ai.jadpo`: Anthropic, OpenAI and the rest) |

Not built yet: `scanning`, `files` through a package, and D1 ([What is
built](#what-is-built)).

Some jobs look like capabilities and aren't:

- **Delivering events** happens inside Jadpo, from your main database, so you
  need no queue service.
- **Telemetry** has its own section in `application { }`, and uses
  OpenTelemetry ([Telemetry](16-built-in-services.md#telemetry)).
- **Feature flags, rate limits, sessions and idempotency keys** each name a store.
- **SMS** is sent through a package such as Twilio's, because nothing built
  into Jadpo sends it. Its text still comes from your translations.
- **Checking a code against a licensed list,** such as IATA's airports or
  Vocalink's sort codes, is a job for a library package that has the list
  ([Checking a code against its
  list](19-standard-library.md#checking-a-code-against-its-list)).

### One `connections:` block

Every connection is an entry in `connections:`, and is a built-in driver or a
package. One connection is one resource, such as a bucket or a queue, not a
whole vendor account. The place that names it says what it is for:

| Where | Names |
|---|---|
| `store:` on an entity, a cache or a `File` field | Its database, cache or file store |
| `email:`, `publishing:`, `receiving:`, `documents:`, `bot_check:` in `application { }` | The connection for that job |
| `search:` | A search engine. PostgreSQL when left out |

Schedules use the target's own timer unless you say otherwise. Using a
connection for a job its package can't do is a compile error.

Here is the email from above through a mail package. Only `app.jadpo` and its
settings change. (Resend's is the only mail package Jadpo has, so you would
write this one for Postmark yourself.)

```jadpo fragment
// app.jadpo
application {
    connections: {
        postmark: {
            package: Postmark.v1
            domains: [marketing]
            credential: config.postmark_token
            environment: config.postmark_environment
            message_stream: "outbound"
        }
    }
    email: {
        connection: postmark
        from: config.mail_sender
    }
}
```

### What a provider does beyond the capability

Whatever is special to one provider is an ordinary operation of its package,
called from an action or subscriber in a domain the connection lists. For a
mail provider that might be hosted templates
(`postmark.email.send_with_template(...)`), suppression lists or campaigns. The
same connection does both jobs.

- **Bounces and complaints are the package's own webhook events,** such as
  `Postmark.BounceWebhook`. If you change provider, rewrite the subscribers
  that read them.
- **Mail sent through a hosted template** isn't in the development inbox, and
  gets no health score and no automatic template check. Add a contract case to
  check it instead.

### How a package provides a capability

A file named after the capability, `provides/<capability>.jadpo`, connects each
thing the capability does to one of the package's operations:

```jadpo fragment
// packages/postmark/v1/provides/email.jadpo
provide email {
    send: {
        call: email.send
        input: {
            From: message.from
            To: message.to
            Subject: message.subject
            HtmlBody: message.html
            TextBody: message.text
            MessageStream: settings.message_stream
            Attachments: {
                each: message.attachments
                as: {
                    Name: item.name
                    Content: item.content
                    ContentType: item.content_type
                }
            }
        }
        receipt: response.MessageID
        failures: {
            inactive_recipient: EmailFailure.recipient_rejected
        }
    }
    limits: {
        attachments: 10mb
    }
    domain: {
        dkim: {
            selectors: ["*pm"]
        }
        return_path: {
            at: "pm-bounces"
            cname: "pm.mtasv.net"
        }
    }
}
```

| Line | What it does |
|---|---|
| `send: {` | The one thing `email` does |
| `call: email.send` | The package's operation that does it |
| `From: message.from` | Fills the operation's input from the message |
| `each: message.attachments` | Makes one element for each attachment, called `item` inside `as:` |
| `receipt: response.MessageID` | Where the provider's id for the message is |
| `inactive_recipient: EmailFailure.recipient_rejected` | Turns a failure of the package's into one of the capability's |
| `attachments: 10mb` | The most the provider accepts in one email |
| `domain: {` | The DNS records the provider needs, for `jadpo email check-domain` |

A mapping is data: field paths, literals, lists, blocks, tables of enum
variants, and `each:` with `as:`. It has no expressions or calls, so anything
to compute goes in the package's decoders and encoders. The compiler checks
both sides, and any mistake is `package.provider_invalid`.

A package can't fill `database`, `cache` or `schedules`, which only Jadpo's own
drivers do. A mapping for `files` or `scanning` is `toolchain.not_built_yet`.

#### Mapping `email`

- **`input:` uses the operation's field names.** The wire names come from the
  types, and aren't written out as they are in the sketch above.
- **The connection needs no `domains:`** when only `email:` names it.
- **Attachments are part of the job.** A `File` field on an `EmailMessage` is
  an attachment, read from its store when the message is sent. A provider that
  can't send them can still be a package, but not the email connection.
- **Providers without idempotency keys,** such as Postmark, SES, SendGrid and
  Mailgun: an email whose sending ends in `outcome_unknown` is held for an
  operator, and not sent again ([Delivery: at least once, safe to
  repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)).
- **Bulk mail has its own connection,** `email: { bulk: }`. A package can fill
  it only if its mapping gives the unsubscribe headers ([Bulk
  mail](16-built-in-services.md#bulk-mail)).

`domain:` says which DNS records the provider needs, and [`jadpo email
check-domain`](16-built-in-services.md#jadpo-email-check-domain) checks them.
Leave out any part. With no `domain:`, only the general checks run.

| Part | Says |
|---|---|
| `spf: { at: include: }` | The provider's include, and the name that holds the SPF record |
| `dkim: { selectors: cname: }` | The selectors it signs with and, if it keeps the keys, where each one's `CNAME` points |
| `return_path: { at: }`, with `mx:` or `cname:` | Where bounces go |

`at:` is the part before the domain, so `"send"` is `send.<domain>`. In a
selector or a target, `*` stands for what differs by account or region, as in
Postmark's `*pm` and Resend's `feedback-smtp.*.amazonses.com`.

#### Mapping `publishing`

`provides/publishing.jadpo` maps `publish:` onto an operation, and fills its
fields from the event ([How queues are received](#how-queues-are-received)).

#### Mapping `documents`

`provides/documents.jadpo` maps `pdf:` onto an operation that changes nothing
at the provider (`changes: false`, or `idempotent: true`). `document.html` is
the document, and `pdf:` names the `Bytes` field of the answer that has the
PDF:

```jadpo fragment
// shared/providers/acme_pdf/v1/provides/documents.jadpo
provide documents {
    pdf: {
        call: pdfs.render
        input: {
            html: document.html
            paper: settings.paper
        }
        pdf: response.pdf
    }
}
```

If the answer is the PDF itself, as Gotenberg's is, use an operation whose
`output:` is `Bytes` ([An answer read whole](#an-answer-read-whole)), and write
`pdf: response`. `document.html` can also fill a `Bytes` field, which a
multipart body sends as a file ([Gotenberg's
package](#running-a-service-in-a-container)).

`documents: { connection: }` names the connection, which then needs no
`domains:`. `documents.pdf` renders through it
([PDFs](16-built-in-services.md#pdfs)).

#### Mapping `files`

A package can't fill `files` yet, and once it can, it must do the whole job.
Media services such as Cloudinary and Uploadcare don't, so they are ordinary
packages.

### Erasing a person at a provider

When you erase a person, any provider that holds their data must erase it too:

1. The package names its erasure operation in `provider.jadpo`: `erasure: {
   call: customers.delete  by: CustomerId }`.
2. Your connection names the field with the provider's key for the person:
   `erasure: { key: User.stripe_customer_id }`.
3. When you erase someone, Jadpo erases them in your app in one transaction,
   then calls each provider, trying again until each has confirmed.

The email that says the erasure is complete
([Erasure](15-personal-data.md#erasure)) is sent only once every provider has
confirmed. A call that keeps failing is held for an operator. If the key is
itself personal data, such as an email address, Jadpo keeps the copy only until
it is delivered, and lists it in the personal-data report.

A connection that receives personal data and can't erase it is a compile error,
unless you accept it with `ErasureNotPossible`
([Acceptances](18-records-and-manifest.md#acceptances)) and say why the data
stays, such as for tax records. The personal-data report lists that too.

You can also write your own `PersonErased` subscribers.

### In development

In `jadpo dev` nothing leaves your machine. Published events go to a log in the
console, search uses PostgreSQL whatever production uses, and the cache is in
memory. [How packages, connections, capabilities and services fit
together](#how-packages-connections-capabilities-and-services-fit-together) has
a table of where each connection goes in `jadpo dev`, in tests and on each
target.

### Reports

- **The manifest** has each connection's capabilities, hosts, services and targets.
- **The network report** labels each host with its connection and capability.
- **The personal-data report** lists the connections that receive marked fields
  ([Where personal data goes](15-personal-data.md#where-personal-data-goes)),
  which of them can erase, and what you accepted for those that can't.

### Targets

A target is where a deployable runs: natively, or on Cloudflare Workers. `jadpo
check` refuses a deployable that uses a connection its target can't run, and
names what to use instead (`deployable.target_unsupported`).

| Connection | Native | Workers |
|---|---|---|
| A package that calls an HTTP API, and `Driver.webhook` | Yes | Yes |
| The disk driver | Yes | No |
| A cache in memory | Yes | No |
| SMTP | Yes | Yes, but not on port 25, which Cloudflare blocks. Use 587 |
| R2 and Queues bindings | No | Yes |
| [Matter](#matter-devices) | Yes | No, since a Worker can't reach the devices' network |
| A service in a container, run by Jadpo | Yes | No. Give the connection a `host:` |

On Workers, schedules run from Cloudflare cron.

Jadpo works out which connections a deployable reaches from the routes and
background work it runs, and everything they call. Every deployable reaches a
cache, because its writes clear it. One whose answers hold a `File` reaches the
stores your records keep files in, because it signs their links. So does one
that runs subscribers, because it deletes the files no record holds. A
deployable with no `target:`, or an app that declares no deployables ([Declared
deployables](14-tooling.md#declared-deployables)), is refused nothing.

### Choosing a provider when deploying

> This isn't built yet. It will be when the first app that other people run
> needs it.

An app that other people deploy could declare every connection it supports, and
let a setting choose one when the app starts:

```jadpo fragment
// app.jadpo
email: {
    connection: config.mail_provider
    from: config.mail_sender
}
```

Every connection would still be compiled, checked and reported, and one that
isn't chosen would need no credential.

## Proving a package works
<!-- topic: proving-a-package-works -->

Each capability has a conformance suite: a set of checks that any package
filling it must pass. `jadpo package conform <package> <capability>` runs it in
your app.

By default nothing leaves your machine. The suite sends its requests to a local
fake, which answers from the package's recordings. Each case goes through the
package's own mapping, requests and types. A case that fails is
`conform.failed`.

With `--live`, it uses the provider's real API through your app's connection.
It is refused (`conform.refused`) when there is no such connection, or its
credential or address isn't set.

| Capability | What the suite checks | With `--live` |
|---|---|---|
| `ai` | Six cases ([The conformance suite](21-ai.md#the-conformance-suite)) | Yes |
| `email` | A message; one with text only; one with an attachment; and each failure read as its `EmailFailure` | Yes, sent to your app's own sender address. Skips the failures, since a provider can't be asked to refuse |
| `receiving` | A batch of two messages; an empty queue; and acknowledging a message | No: it would take your app's messages off its queue |
| `publishing` | A message; a `503`, which is tried again; and each declared failure | No: it would put a message on your queue |
| `search` | Keep; search, with two ids read best first; no hits; and remove | No: it would fill your index |
| `bot_check` | A pass; a fail; a pass that scores too low, skipped if the package reads no score; and a `503`, which refuses the request | No: a token comes only from a person's browser |
| `documents` | Rendering a document; and a `503`, read as `unavailable` so the delivery tries again | Yes, rendering one document. Skips the `503` |

For `email` and `documents`, `--live` is refused when `email:` or `documents:`
names another connection.

### What a release shows

`jadpo package check` and the [verifier](#the-verifier) run the suite of each
capability a package fills. The release's facts say how it went, as in
`conformance  email: conforms, 4 passed`, and hold for that release's files
only. A package that fails can still be published, but the registry doesn't
list it for that capability.

Your app's own integrations run the suite against the provider as part of the
contract run ([Tests and fakes](#tests-and-fakes)).

## Provider calls in development
<!-- topic: provider-calls-in-development -->

In `jadpo dev`, every call to a provider is faked, so nothing leaves your
machine and you need no credential. When you want real answers, let chosen
calls through to the provider's sandbox. Calls never go to the live service.

### Faked answers

A faked call is answered by the first of these there is:

1. what `jadpo calls script` set for it ([Scripting the next
   answer](#scripting-the-next-answer));
2. the operation's recording, if the package has one, with its placeholders
   filled in;
3. a valid value of the operation's output type, made up by Jadpo ([Tests and
   fakes](#tests-and-fakes)).

A connection's credential, environment or address that isn't set gets a
stand-in, so the app starts without one.

### Letting calls through to the sandbox

List them under `development: { sandbox: }` on the connection. Each is an
operation, or a whole resource such as `bookings`. A name the package doesn't
have is `connection.value_invalid`:

```jadpo check project=e72d-development file=config.jadpo hidden
config {
    couriers_environment: ProviderEnvironment {
        default: ProviderEnvironment.sandbox
    }
}
```

```jadpo check project=e72d-development file=shared/providers/acme_couriers/v1/package.jadpo hidden
/// Acme Couriers' booking API.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=e72d-development file=shared/providers/acme_couriers/v1/provider.jadpo hidden
/// Acme Couriers' booking API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    error_code: "error.code"
}
```

```jadpo check project=e72d-development file=shared/providers/acme_couriers/v1/resources/bookings.jadpo hidden
public resource bookings {
    create: {
        method: HttpMethod.post
        path: "/v1/bookings"
        input: CreateBooking
        output: Booking
        changes: true
        idempotent: true
        failures: [SlotTaken]
        source: PackageSource.written
        docs: "https://docs.acme-couriers.example/bookings"
    }
}
```

```jadpo check project=e72d-development file=shared/providers/acme_couriers/v1/types/postcode.jadpo hidden
/// Where a collection is.
public type Postcode = Text {
    max_length: 8
}
```

```jadpo check project=e72d-development file=shared/providers/acme_couriers/v1/types/booking_id.jadpo hidden
/// The courier's reference for a booking.
public type BookingId = Text {
    max_length: 40
}
```

```jadpo check project=e72d-development file=shared/providers/acme_couriers/v1/types/create_booking.jadpo hidden
/// What booking a collection takes.
public type CreateBooking = Object {
    postcode: Postcode {
        personal: PersonalData.contact
    }
}
```

```jadpo check project=e72d-development file=shared/providers/acme_couriers/v1/types/booking.jadpo hidden
/// A booked collection.
public type Booking = Object {
    id: BookingId
}
```

```jadpo check project=e72d-development file=shared/providers/acme_couriers/v1/failures/slot_taken.jadpo hidden
/// The slot went before the booking arrived.
public type SlotTaken = Failure {
    kind: FailureKind.conflict
    message: "That slot is taken."
}
```

```jadpo check project=e72d-development file=domains/shipping/failures/slot_gone.jadpo hidden
/// The slot the customer chose has gone.
type SlotGone = Failure {
    kind: FailureKind.conflict
    message: "That slot has gone; choose another."
}
```

```jadpo check project=e72d-development file=domains/shipping/actions/book.jadpo hidden
use app { couriers }
use shipping/failures { SlotGone }
use shared/providers/acme_couriers

/// Books a collection with the courier.
action book(postcode: AcmeCouriers.Postcode) fails SlotGone -> AcmeCouriers.Booking {
    return attempt couriers.bookings.create(
        AcmeCouriers.CreateBooking {
            postcode: postcode
        }
    ) {
        slot_taken: SlotGone
    }
}
```

```jadpo check project=e72d-development file=app.jadpo
application {
    connections: {
        couriers: {
            package: AcmeCouriers.v1
            domains: [shipping]
            environment: config.couriers_environment
            development: {
                sandbox: [bookings.create]
            }
        }
    }
}
```

They go to the sandbox once its credential is in `.env.local`. Until then they
stay faked, and `jadpo dev` says which setting to set.

If the connection's environment is `live`, `jadpo dev` won't start
(`cli.dev_start_failed`).

To change it for one session, and keep nothing, use `jadpo dev --sandbox
couriers.pickups.create` to let a call through, or `--fake couriers` to fake a
connection.

### Scripting the next answer

`jadpo calls script <operation> <failure>` sets an operation's next answer, as
`fakes:` does in a test ([Fakes for
integrations](13-testing.md#fakes-for-integrations)). Use it to try what your
app does when a call fails.

Fakes remember nothing. If your code creates an object and then reads it, let
both calls through, or script the read.

### The call log

Every call is logged, faked or real, with its input and answer in full, how
many tries it took, how long, and where the answer came from: `recording`,
`generated`, `scripted`, `sandbox` or `service` (a service Jadpo runs). Secrets
are never logged.

| To see | Run |
|---|---|
| The calls | `jadpo calls`, with `--connection`, `--operation` or `--request` to narrow it |
| One call | `jadpo calls show <id>` |
| A request's calls beside its queries | `jadpo trace <request>` |

Add `--json` to any of them. The last 500 calls are kept, in `build/dev/`,
which is never committed. This is the only place where values are shown in
full: elsewhere, [Debugging](17-debugging-and-review.md) hashes text, and
production's telemetry has no values at all
([Telemetry](16-built-in-services.md#telemetry)).

`jadpo dev` lists the calls under each request:

```text
jadpo dev, started 07:34:33
listening on http://localhost:3918
    routes     2 routes
    settings   2 checked
    providers  couriers faked
    console    http://localhost:3919 · what each request did
serving: saves reload, press ctrl-c to quit
req_58d4  POST /pickups                      201   9 ms   127.0.0.1
  └─ couriers.pickups.create · generated · answered
req_9588  POST /pickups                      409 pickup_slot_gone   1 ms   127.0.0.1
  └─ couriers.pickups.create · scripted · slot_taken
```

[Fakes and the development call log](#fakes-and-the-development-call-log) has
the details.

## What a provider description costs your build
<!-- topic: compile-time -->

A provider's own description of its API can be very large:

| File | Size |
|---|---|
| Stripe `openapi/spec3.json` | 8.3 MB |
| AWS S3 Smithy model | 3.0 MB |
| AWS EC2 Smithy model | 6.7 MB |

None of that slows your build, because the compiler never reads it. An importer
reads a description once and writes the package. When you build, the compiler
loads only the resources your app calls, and remembers its check of each
package, so one that hasn't changed costs nothing after the first build.

## Tests and fakes
<!-- topic: tests-and-fakes -->

Every package has a generated fake, so `jadpo test` never calls a provider. By
default an operation answers with a valid value of its output type. To choose
the answer, or make the call fail, list it under `fakes:` ([Fakes for
integrations](13-testing.md#fakes-for-integrations)):

```jadpo fragment
test "a taken slot is reported" {
    fakes: {
        couriers.bookings.create: [slot_taken]
    }
    ...
}
```

The answers are used in order. Everything else is real: retries, decoding,
mapping, and the package's own actions.

- **An answer must fit the package's types,** so a fake can't return something
  the provider never would. Write the clean type, never the provider's own
  form.
- **Fakes keep idempotency keys as the provider does,** and also accept `lost`
  and `in_use` as answers ([Several changing calls through a
  package](#several-changing-calls-through-a-package)).
- **For OAuth,** give the fixtures' records grants with `grants:` ([OAuth
  grants in tests](13-testing.md#oauth-grants-in-tests)).

### Against the sandbox: the contract run

`jadpo test --kind contract` runs your tests against the provider's sandbox.
Its cases are the tests that reach a provider operation, through anything they
call or set off. A call that `fakes:` scripts is still answered from the
script, and every other call goes to the sandbox.

- **Settings** are read as `jadpo dev` reads them, from the environment and
  then `.env.local`. If a connection is `live`, or a setting is missing,
  nothing is sent
  ([`test.contract_refused`](../errors/test.contract_refused.md)).
- **Every operation you wrote from the provider's documentation needs a case,**
  unless a recording confirms it. Without one the run fails
  ([`test.contract_uncovered`](../errors/test.contract_uncovered.md)). A case
  that scripts its answer doesn't count.
- **Your own integrations' conformance suites run too,** where `ai:` or
  `email:` uses them ([Proving a package works](#proving-a-package-works)).
- **To run some of the cases,** give a path, a line, `--name`, `--failed` or
  `--affected`. That skips the check for missing cases, and the suites.
  `--watch` is refused.
- **Each case runs once,** without the crash reruns `jadpo test` makes, since
  each would send its calls again.

A passing run is one line:

```text
$ jadpo test --kind contract
✓ 3 passed  3 contract cases · email conforms live in 2.4 s
```

One that leaves an operation unchecked names it:

```text
$ jadpo test --kind contract
✗ error  `couriers.bookings.cancel` has no contract case
  --> shared/providers/acme_couriers/v1/resources/bookings.jadpo:2:5
   │
 2 │     cancel: {
   │     ^^^^^^ no case sent it to the sandbox
  reason  It was written from the provider's documentation and no recording confirms
          it, so a contract run is what checks it against the provider, and none of
          its cases sent it to the sandbox: no case reaches it, or each that does
          scripts its answer.
  next    Write a test that reaches `couriers.bookings.cancel` with no `fakes:` answer
          for it, or confirm it with `jadpo package record couriers bookings.cancel`
          (agent)
  rule    test.contract_uncovered

✗ contract run failed  3 contract cases · 1 operation with no case
```

#### Reporting what a package can't decode

When a provider changes its answers and a package can no longer read them, your
contract run can tell the package's publisher, through the registry. It sends
nothing unless you turn it on:

```jadpo check project=contract-reports file=app.jadpo
application {
    packages: {
        report_decode_failures: true
    }
}
```

For each answer that couldn't be decoded, it sends [`POST
decode-failures`](#the-registry-protocol) with the package's name and version,
the operation and the answer's shape: each place in it, and the kind of value
there. **No value is sent.** A member name that isn't one of the type's fields,
such as a customer's id, goes as `*`.

Only packages from the registry are reported, never one from git, a folder or
your own app. The footer counts the reports:

```text
$ jadpo test --kind contract
...
✗ 1 failed  1 contract case · 1 decode failure reported
```

If the registry can't be reached, that is one `alert` line, and the run's
result stands. Any value but `true` or `false` is
[`package.decode_reports_invalid`](../errors/package.decode_reports_invalid.md).

#### The scheduled contract run

`jadpo ci init github` writes `.github/workflows/jadpo-contract.yml`, if your
contract run would send anything. It runs every Monday, and when you start it
by hand, but never on a pull request ([Generated
CI](14-tooling.md#generated-ci)). Each setting comes from a repository secret
of the same name, which you add in GitHub with the sandbox's value:

```yaml
      - name: Run the tests against the sandboxes
        run: jadpo test --kind contract
        env:
          COURIERS_API_KEY: ${{ secrets.COURIERS_API_KEY }}
          COURIERS_ENVIRONMENT: ${{ secrets.COURIERS_ENVIRONMENT }}
```

A secret you haven't added counts as not set. The setting's default is used or,
without one, the run is refused and names it. On another CI service, run `jadpo
test --kind contract` on a schedule with the same variables.

## What reviewers see
<!-- topic: what-reviewers-see -->

The approval report ([Reviewing a
change](17-debugging-and-review.md#reviewing-a-change)) lists what each change
does with outside services:

- operations called for the first time, and the domains that call them;
- data sent to a provider for the first time, with [personal
  fields](15-personal-data.md#marking-personal-fields) flagged;
- packages installed or upgraded, with what changed in the parts your app uses
  ([Package upgrades](18-records-and-manifest.md#package-upgrades) says which
  need a person);
- operations written by hand and not yet confirmed by a recording.

These are listed too, and each needs a person to accept it:

- a new outside host;
- a service's new or changed image, and each new host in its `outbound:`;
- a package from someone else's git repository, marked unverified;
- a connection that receives personal data and can't erase it.

## How the package format is read
<!-- topic: how-the-package-format-is-read -->

These are the exact rules behind [The package format](#the-package-format).
Read them when you write a package by hand, or when a check refuses one.

### Names

- **A package's name is its folder's.** `packages/acme_couriers/v1/` is
  `AcmeCouriers.v1`, and the index must say the same (`package.name_mismatch`).
- **A version label** is `v` and digits, in groups joined by single
  underscores: `v2` or `v2024_06_20`. The lock sorts the groups as numbers.
- **Taken names.** A package's folder can't have the name of a domain or a
  library, its name in code can't be a declaration's, and an installed package
  and your own integration can't share a name (`package.name_taken`).
- **Reserved names.** `Stripe`, `Twilio` and `GitHub` are kept for official
  packages, so your own integration can't use them.

### Using a package from your code

- **`use packages/<name>`** brings in an installed package, and `use
  shared/providers/<name>` your own. There is no `{ ... }` form. `jadpo fmt`
  puts these lines after the domains'.
- **Everything is written through the package's name:** a type
  (`Postcodes.UkPostcode`), a failure (`fails Postcodes.InvalidPostcode`), a
  type built from a value (`Postcodes.UkPostcode(text)`) and a library's
  function (`Postcodes.uk.parse(text)`).
- **A package's failure keeps the package's code,** which isn't compared with
  your app's.
- **Inside a package,** code sees only its own declarations and what is built
  in, with no `use` lines ([What package code may
  do](#what-package-code-may-do)).

### The index: `package.jadpo`

A mistake here is `package.index_invalid`.

| Part | Rule |
|---|---|
| A `///` description | Required |
| `licence:` | Required. `Licence.proprietary` is refused for an installed package, unless it came from git or another Jadpo app |
| `jadpo:` | Required: a major and minor number, as text. Jadpo compares it with nothing yet |
| `publisher:` | Optional: a handle, such as `@acme`. Changing only this needs no new major version |

### `provider.jadpo`

A package with `resources/` needs this file (`package.provider_missing`), and
can't have `translations/` (`package.provider_translations`). Other mistakes
are `package.provider_invalid`.

- `protocol:` is required.
- `hosts:` takes `live:` and `sandbox:`. It can't be used with `runs:`.
- `idempotency:` needs a `window:`.
- `runs:` needs `image:`, a name with its digest, `<name>[:<tag>]@sha256:<64
  hex digits>`, and `port:`, from 1 to 65535. `asks:` is a list of host names
  in lower case, with no scheme, port, path or wildcard.

### The digest and the lock

- **The digest** is `sha256:` and the SHA-256 of one line for each file, `<the
  SHA-256 of its bytes>  <its path>`, sorted by path. Hidden files are left
  out. So a file that is changed, added or removed is
  `package.digest_mismatch`.
- **Each installed package needs its line in `jadpo.lock`**
  (`package.not_locked`), and each line needs its package
  (`package.not_installed`). A `link` line names a checkout instead ([How
  packages are installed and linked](#how-packages-are-installed-and-linked)).

### What isn't checked in your app

- **An installed package's tests, `recipes/` and `sample/`** count only towards
  its digest. Your own integration's tests run with your app's.
- **Advice about a package's own code.** A newer Jadpo may have a new
  suggestion, such as `package.standard_candidate`, or a `publish.` rule. That
  is for the package's publisher, so `jadpo check`, `add` and `update` show it
  as an `alert` and carry on, and `--json` lists it under `package_alerts`. Any
  other error still stops you, and so does anything in your own integration.

## How the surface and the publishing bar work
<!-- topic: how-the-surface-and-the-publishing-bar-work -->

This is the detail behind [A package's surface](#a-packages-surface) and
[Developing and publishing a package](#developing-and-publishing-a-package).

### What the surface lists

Only `public` declarations are listed, in this order: the package; the
provider; operations; actions; library functions; messages (`message
translations.<message>`); types; failures; and recipes. A library has no entry
of its own, because its functions do.

| Entry | Holds |
|---|---|
| The package | `kind`, `licence`, `jadpo`, `publisher`, a `guide` line when there is a `GUIDE.md`, a `locale` line for each language it has text in ([Packages' text in an app](10-configuration-and-time.md#packages-text-in-an-app)), and `version` when known |
| The provider | `protocol`, `host live`, `host sandbox`, `runs image`, `port`, each `asks` host, `credential`, `idempotency header` and `window` |
| An operation | `request` (its method and path), `input`, `output`, `output_at`, `changes`, `idempotent`, `fails`, `source` (`written` or `imported`, with its documentation page), and `confirmed` when it has a recording |
| A function | `signature`, and a `fails` line for each failure |
| A type | Its rules, fields or variants |
| A failure | `kind`, `code`, `message`, and `wire_status` and `wire_name` where it has them |

Fields, rules and variants are sorted by name, so moving code around changes
nothing. Names are written as the package writes them, without its own name in
front.

> Polls and capability mappings aren't in the surface yet. Settings, webhooks,
> polls and erasure aren't in the provider's entry yet.

### Where it is kept

- **In a package's own repository,** `jadpo package check` writes it beside
  `package.jadpo`.
- **In an app that installs the package,** it is a committed file covered by
  the digest. `jadpo check` doesn't write it again, and `jadpo records` doesn't
  list it.
- **For your app's own integrations,** `jadpo check` writes it to
  `build/providers/<name>/<version>/surface.jadpo_record`.

### `jadpo package check`

It takes the package's folder, which is the current one by default. It compiles
the package in an empty app and runs its `.test.jadpo` files there. Each item
of the bar passes, fails, or isn't checked yet. The surface is written whenever
the package compiles and its version is allowed, even if something else fails,
so you can read what changed.

The rule `type.standard_exists` applies only to a package's public types. Its
private types may copy the provider's form before it is converted.

### How the version is chosen

A release is a git tag, `v<version>`, whose committed `surface.jadpo_record`
names the package. `jadpo package check` compares the surface with the last
release your checkout is based on:

| What changed in the surface | The next version |
|---|---|
| Nothing but descriptions, files, sources and recordings | A patch |
| A new entry; a new host for the provider; or a new `jadpo` or locale | A minor version |
| Anything removed or altered: a new `fails`, a field added or given another type, a variant added, another licence, a host moved or dropped | Refused. It breaks apps, so it must be a new package, such as `Postcodes.v3` |

The first release is the major version its label names: `v2` is 2.0.0, `v0` is
0.1.0, and a dated label such as `v2024_06_20` is 1.0.0. Outside git, every
check is a first release. If nothing in the folder changed since the last
release, the version is that release's, checked against the one before it.

### What `jadpo package show` accepts

Name a package by its folder (`postcodes`), its name in code (`Postcodes`),
with its version (`Postcodes.v2`) or, from the registry, by its name there
(`@acme/postcodes`). `update` and `remove` take the same names. Add a
declaration to see it alone: `uk.parse`, `UkPostcode`, `bookings.create`. Lists
cut a long line with `…`; the declaration's own screen and `--json` have all of
it.

## How a release's facts, change record and fingerprints are worked out
<!-- topic: how-a-releases-facts-change-record-and-fingerprints-are-worked-out -->

This is the detail behind [What a release shows](#what-a-release-shows), [The
changelog](#the-changelog), [Search](#search) and [The
verifier](#the-verifier).

`jadpo package check` prints the facts and changes above its bar. This is a
provider package with an earlier release:

```text
$ jadpo package check
Facts
  kind      provider
  hosts     https://api.acme-pay.example
            https://sandbox.acme-pay.example
  changes   customers.create
  erasure   not declared
  storable  CustomerId
  failures  none
  contract  1 of 2 operations confirmed

Personal data sent
  to https://api.acme-pay.example
  to https://sandbox.acme-pay.example
  customers.create  CustomerRequest.notes  health, sensitive

Changes since 1.0.0
  + new host       provider          https://sandbox.acme-pay.example
  + personal data  customers.create
    CustomerRequest.notes to https://sandbox.acme-pay.example

Publishing bar
...
```

A row is left out only when it can't apply, so a library's facts are shorter.
`jadpo package show` prints the same, and `--json` has every fact in full.

### The facts

They cover everything the code can do, private operations included, so a
hostile release can't hide a call behind a public action.

| Fact | What it lists |
|---|---|
| `hosts` | The provider's `hosts:` and each `asks` host, or "the service Jadpo runs" or "the address its connection gives" when it names none |
| `changing_calls` | Every operation that changes something at the provider |
| Personal data sent | Each marked field, for each host it reaches, with its operation and categories. `decided_only` means the value only decides what is sent |
| `not_personal` | Each field labelled `personal: none`, in the same way |
| `storable_types` | What an app may store: all a library's public types, but only a provider's plain values, never its objects or enums |
| `standard_candidates` | Types that Jadpo may already have, where the author declined the suggestion, and free text left unmarked |
| `last_contract_run` | When the newest recording was made, or `null` with none |

The registry adds which Jadpo releases the package works with.

### The change record

It compares the surface with the last release's. The entries are `added`,
`removed`, `new_failure`, `new_host` and `retyped`, whose `detail` says what
the entry is now and what it was (`max_length: 30, was max_length: 20`). A
change to descriptions, files, sources or recordings alone isn't listed.

It compares the facts too:

- `personal_data_sent`, for each field newly sent to a host;
- `marked_not_personal`, for a field the last release sent with a category and
  this one labels `none` (`Customer.notes, was health`).

If this Jadpo can't compile the last release, everything sent counts as new.
`jadpo package check` writes the list in `CHANGELOG.md` from these entries.

A new major version is compared with the newest release of any version, so
`Postcodes.v3` shows what changed since `Postcodes.v2`. Nothing in the change
record refuses it.

### Changed behaviour

The last release's tests and examples are run against the new code. Each one
that fails, or no longer compiles, is a `behaviour_changed` entry, and fails
the bar with `publish.behaviour_changed`.

If the change is a fix, say so on a line under the new version's list in
`CHANGELOG.md`, with the reason: ``Fix `uk.parse`: why it had to change``.
Without a reason it doesn't count.

### `jadpo package verify`

`jadpo package verify <folder> [--previous <folder>]` runs the same bar, but
writes nothing and reads no git tags. With no `--previous`, it is a first
release. It also checks that the committed surface and the changelog's list
match the code (`publish.stale_files`).

Its `--json` has `package`, `version`, `passed`, `bar`, `surface`, `facts`,
`change_record`, `fingerprints`, `previous` (`since`, `ran` and each `failed`)
and `jadpo`, the release it was checked with.

### Fingerprints

Fingerprints find copies of the same code under different names. Each public
declaration has `source`: the SHA-256 of its code as the formatter writes it,
without its description, comments, visibility, `decline` lines or own name. In
functions and actions, parameters and variables are named by position, so a
renamed copy has the same `source`. A type's fields keep their names.

Each operation, action and function also has a `shape`, with a `digest` for
exact matches:

- `inputs` and `output`, as standard types and their limits, such as `Text {
  max_length: 20, min_length: 5 }`, `{ note: Text?, outward: Text }` or `Enum {
  england, wales }`, with `…` where a type contains itself;
- `failures`, by kind;
- `effects`: `calls` and `changes`.

A recipe has none.

## How the registry commands work
<!-- topic: how-the-registry-commands-work -->

This is the detail behind [Installing and updating from the
registry](#installing-and-updating-from-the-registry), [Yanks, takedowns and
advisories](#yanks-takedowns-and-advisories), [Search](#search) and [Developing
for the registry](#developing-for-the-registry).

The registry is `https://jadpo.dev/registry/v1/`. To use another, such as
`https://staging.jadpo.dev/registry/v1/` or a local one, set `JADPO_REGISTRY`
to its address, over HTTPS or on this machine, and `JADPO_REGISTRY_KEY` to the
keys it signs with. One that can't be reached, or that answers wrongly, is
[`registry.unreachable`](../errors/registry.unreachable.md).

### `add`

```text
$ jadpo package add @acme/postcodes
✓ Added Postcodes.v2 2.1.0
    folder     packages/postcodes/v2
    source     registry @acme/postcodes
    publisher  @acme, verified
    age        first released 2026-08-14, 81 days ago
    log        entry 412 of 1024
    surface    matches its code

Facts
  kind      library, pure
  storable  OutwardCode, UkPostcode, WrittenPostcode
  failures  uk.tidy: InvalidPostcode

✓ package added  Postcodes.v2 2.1.0 · 1 function · 3 types · 1 failure

→ jadpo package show @acme/postcodes  shows what it offers
```

The lock's line is `package Postcodes.v2 version 2.1.0 registry @acme/postcodes
digest sha256:…`. A yanked release is `install.yanked`, even if you name it
with `--to`. A pre-release is installed only if you name it.

`add` and `update` check a release in this order. The first check that fails
stops them (`install.not_proved`), and the lock and `packages/` stay as they
were:

1. The registry's log is signed, with a key you hold if you hold any, and only
   adds to the log you last saw, which is kept in `.jadpo/registry_head`.
2. The log has this release.
3. The downloaded files have the digest that is in the log.
4. The package compiles, and its surface matches its code.
5. The files say what the registry said: the name, publisher, version, digest
   and surface.

The facts on the screen are worked out from those files, not taken from the
registry.

### `update`

It takes the newest release of the major version you have that is at least
three days old, or is marked urgent. It never takes a yanked release, a
pre-release or an older one. What it leaves, it lists:

```text
$ jadpo package update postcodes
Newer, not taken
  2.2.0  1 day old, taken from 2026-11-05
  3.0.0  a new major, added beside this one with `jadpo package add`

✓ Postcodes.v2 is up to date  2.1.0 · registry @acme/postcodes · 2 newer

→ jadpo package update postcodes --to 2.2.0  takes it now, after showing its facts
```

When it takes one, it shows the facts, any new publisher, and every change
since the version you had. An urgent release says why:

```text
$ jadpo package update postcodes
✓ Updated Postcodes.v2 from 2.0.0 to 2.0.1
    folder    packages/postcodes/v2
    source    registry @acme/postcodes
    released  2026-11-03, today
    urgent    ADV-7: Reads the wrong outward code.
    surface   matches its code

Facts
  kind      library, pure
  storable  UkPostcode, WrittenPostcode
  failures  uk.tidy: InvalidPostcode

Change record, 2.0.0 to 2.0.1
  ~ behaviour changed  uk.parse  a fix: it read the wrong outward code

✓ package updated  Postcodes.v2 2.0.1

→ jadpo check  checks the app against 2.0.1
```

### `search <words>`

This sends your words, and `--kind`. With `--from` and `--to` you can search by
type instead: a standard type, or one of your app's. Only the shape of your
type is sent, such as `Text { max_length: 12 }`, never its name or your code.
Results from the standard library come first:

```text
$ jadpo package search uk postcode
Standard library
  text.upper                Its account mentions postcode.

Packages
  @acme/postcodes uk.parse  Its account mentions uk, postcode.

✓ 2 found  1 in the standard library · 1 in a package

→ jadpo package add @acme/postcodes  installs the first package found
```

### `audit`

This asks the registry about advisories for the packages you installed from it.
Packages from elsewhere are counted as not checked. For each advisory it works
out whether your app's code can reach the declaration, leaving out tests. If
your app has errors, that can't be worked out, so every advisory counts as
reached:

```text
$ jadpo package audit
error: `Postcodes.uk.parse` has an advisory: ADV-7
  reason: Reads the wrong outward code. It is against 2.0.0 to 2.1.2, and the app has 2.0.0 and reaches it.
  next: Run `jadpo package update postcodes`, or give `--to` a release that fixes it (human)
  rule: package.advisory

Not reached
  ADV-9  Postcodes.OutwardCode, 2.0.0 to 2.1.2: Too short for some codes.

✗ advisories the app reaches  1 reached · 1 not reached · 1 package

→ jadpo package update postcodes  takes a release that fixes it
```

### `publish [--dry-run]`

Run it in the package's own repository, with the package at its root:

1. It checks that your checkout is exactly the tag `v<version>`, and that
   `origin` has the same tag (`publish.not_at_tag`).
2. It runs the bar, compared with the tag before. A package with no publisher
   stops here (`publish.publisher_missing`).
3. It asks the registry, and waits up to 20 minutes for the registry's own
   check. If the publisher doesn't match, that is `publish.publisher_mismatch`;
   any other failure is `publish.failed`.

With `--dry-run`, nothing is published.

```text
$ jadpo package publish
✓ Asked the registry to release Postcodes.v2 2.1.0
    publisher   @acme
    repository  https://github.com/acme/postcodes
    tag         v2.1.0
    state       pending

Registry's bar
✓ compiles  no errors
✓ tests     3 tests

✓ checked  Postcodes.v2 2.1.0 · not published yet
→ https://jadpo.dev/account/release?id=rel_7d2a  publish it there with your passkey
```

The page is on the registry's own site, so another registry in `JADPO_REGISTRY`
gives a page on its site. `--json` has it as `page`.

### `preview [<folder>]`

This serves a read-only page on your machine, until you stop it. It shows what
the package's page would: the facts, the changes since the last tag, the bar,
the surface, the changelog and the guide. It names what only the registry can
add, such as the written account and which Jadpo releases it works with:

```text
$ jadpo package preview
jadpo package preview  Postcodes.v2 · nothing is published · ctrl-c stops it

  page  http://127.0.0.1:50321/
```

## How packages are installed and linked
<!-- topic: how-packages-are-installed-and-linked -->

This is the detail behind [Installing safely](#installing-safely): what each
command does, and what it refuses.

### `add`

| You give | It installs from |
|---|---|
| A folder with `package.jadpo` | That folder. The lock has its path from your app's root, `../postcodes` |
| `<repository>@v<version>` | Git. `host/owner/name` is fetched over HTTPS; a URL (`https://`, `ssh://`, `file://`, `git@host:`) is used as written; a folder on this machine starts with `.` or `/` |
| Another Jadpo app's folder or address | A package made from its API ([Packages from other Jadpo apps](#packages-from-other-jadpo-apps)) |
| A registry name, or a bare one | The registry ([How the registry commands work](#how-the-registry-commands-work)) |

- **Git runs with your own access,** and never asks for a password. The package
  must be at the repository's root. The lock records the repository, the tag
  and its commit. A tag that isn't there is `install.fetch_failed`, which lists
  the ones that are.
- **Every package is checked before it is copied.** It must compile with no
  errors, and its committed surface must match its code and, from git, its tag
  (`install.surface_mismatch`). Hidden files and a `build/` folder at its root
  aren't copied.
- **`add` refuses** a package you already have, which is a job for `update`,
  one whose name your app uses (`package.name_taken`), and a source with a
  space in its path.
- **A package from someone else's git repository** installs, but `jadpo check`
  then needs a person to accept it (`PackageChange.git_source`).

### `update <name>`

- **From a folder,** it checks the package again and copies it.
- **From git,** it takes the newest `v<version>` tag, never an older one.
- **It refuses** a folder or tag that now has another major version, since that
  is a new package.
- **It prints a review** ([Package
  upgrades](18-records-and-manifest.md#package-upgrades)) of each thing added,
  changed or removed, marked `used by the app` where your code uses it, and
  lists what a person must accept under `Needs a person`.
- **It also repairs.** If someone edited the installed folder by hand
  (`package.digest_mismatch`), `update` installs it again.

### `update <name> --plan`

This shows what an update would do to your app, and writes nothing. For each
change in the package, it lists the actions, routes, jobs and stored fields it
reaches. Then come the errors you would get, the records that would be out of
date, the migration that would follow, and what needs a person:

```text
$ jadpo package update postcodes --plan
✓ Planned Postcodes.v2 from 2.0.0 to 2.1.0, nothing changed
    folder   packages/postcodes/v2
    source   path ../postcodes
    surface  matches its code

Change record, 2.0.0 to 2.1.0
  + added    function uk.outward
    reaches  nothing in the app
  ~ retyped  type UkPostcode      min_length: 6, was min_length: 5
    actions  save_address, tidy_all
    routes   POST /addresses
    jobs     schedule nightly_tidy
    stored   Address.postcode
  - removed  function uk.tidy
    actions  tidy_all
    jobs     schedule nightly_tidy

Would not compile
  ✗ Library `Postcodes.uk` has no function `tidy`
    at  domains/places/actions/tidy_all.jadpo:6

Records out of date
  ~ api/main.jadpo_record

Migration that would follow
  ~ field `Address.postcode` changed  needs a decision: refit

Needs a person
  ~ UkPostcode  field retyped  UkPostcode  Text { max_length: 8, min_length: 5…
  - uk.tidy     removed

✓ upgrade planned  2 reach the app · 1 error · 1 schema change · 2 need a person

→ jadpo package update postcodes  takes 2.1.0
```

A change to the package's or provider's own entry, such as another host,
reaches every call into the package. For a package from the registry, the
change record is the registry's. For others Jadpo works it out without running
the old release's tests, so it can't list changed behaviour.

The command exits 0 whatever it finds. With `--json`, `data` holds `package`,
`from`, `version`, `source`, `updated: false`, `change_record` (each entry with
what it `reaches`: `actions`, `routes`, `jobs` and `stored`), `errors` (`rule`,
`message`, `path`, `line`), `records`, `migration` (each `change` and its
`decision`) and `review`. `--plan` with any other command is
`cli.package_arguments`.

### `remove <name>`

It deletes the folder and its line in the lock. If your code still has `use
packages/<name>`, it refuses and names each file (`install.in_use`).

### `link <folder>` and `unlink <name>`

`link` makes your app use a checkout of the package that you are working on, in
place of the installed copy.

- **What changes.** The lock's line becomes `link <path>`. The old line is kept
  in `.jadpo/links`, which git ignores, and the installed folder stays.
- **What uses it.** `jadpo check`, `test` and `dev` compile your app against
  the checkout, and show its problems at the checkout's paths. `jadpo dev` and
  `jadpo test --watch` watch it too.
- **A link never ships.** When the `CI` variable is set, `jadpo check` and
  `jadpo test` refuse it (`install.link_refused`).
- **`unlink` puts the old line back.** If there was none, it says to add the
  package. `update` and `remove` unlink first.

### Examples in descriptions

A ```` ```jadpo ```` block in the `///` description of a public declaration is
an example, and runs as a test named `example of <name>`. A failure counts as
shown when an example, or one of the package's tests, has a line that calls the
function with `fails <Failure>`.

### The changelog file

`CHANGELOG.md` sits beside `package.jadpo`, and counts towards the digest. It
is `# Changelog`, then a `## <version>` section for each version, newest first.

`jadpo package check` writes the list at the top of a new version's section (`-
first release`, ``- added type `OutwardCode` ``, or `- no change to what it
offers`). Everything below that list is yours, and is kept when the list is
written again. A new version with no words of yours fails the bar
(`publish.changelog_missing`). The section of a released version is never
changed.

## How connections to packages are read
<!-- topic: how-connections-to-packages-are-read -->

This is the detail behind [Connecting in `app.jadpo`](#connecting-in-appjadpo).

### The keys

`package:` names a provider package your app has, with its version, such as
`AcmeCouriers.v1`. It needs no `use` line. A version you don't have, or a
library package, is `connection.package_unknown`.

| Key | When | Its value |
|---|---|---|
| `domains:` | Always | At least one of the app's domains |
| `credential:` | When the package names a credential scheme | A `secret: true` setting |
| `environment:` | When the package has `hosts:` | A `ProviderEnvironment` setting (`.sandbox` or `.live`), never written in source, so each deployment chooses |
| `host:` | When the package has neither `hosts:` nor `runs:`. Optional with `runs:`, and refused with `hosts:` | A `Url` setting. Whether it is HTTPS is checked when calls are made |
| `outbound:` | Only when the package has `runs:` | See [below](#a-service-and-the-hosts-it-asks-for) |
| `timeout:`, `retry:`, `max_concurrent:`, `webhooks:`, `erasure:`, `development:`, `polls:` | Optional | |
| Each of the package's own settings | Unless it has a default | Written out, or from a setting |

A missing key is `connection.key_missing`, a wrong value
`connection.value_invalid`, and a key the package doesn't take
`connection.key_invalid`.

**A package's own settings** are declared in `provider.jadpo`'s `settings:`,
each a `Text`, `Int`, `Decimal`, `Bool` or `Duration`. Its only key is
`default:`, as in `message_stream: Text { default: "outbound" }`. Anything else
is `package.provider_invalid`.

### A service and the hosts it asks for

For a package Jadpo runs in a container, `outbound:` lists which of the hosts
in the package's `asks:` it may reach. A host that isn't in `asks:` is
`connection.value_invalid`.

A host it asks for and you don't grant is `connection.asks_not_granted`. The
service may work without it, so you can decline that with a reason. A
connection with `host:` runs its service elsewhere, so none of this applies.

### The network report

`jadpo check` writes `build/report/network.md` and `.json`: one row for each
host, sorted by connection, with no times or totals, so a change is one line in
a diff.

| Connection | Its row |
|---|---|
| A package with `hosts:` | One for the live host and one for the sandbox, with the setting that chooses |
| A package with no fixed host | The address in its `host:` setting |
| A package Jadpo runs | The service, by its image |
| A database or cache | Its `url:` setting, and the domains that use it |
| The disk | None, since it reaches no host |

The JSON gives each host's `connection`, `address`, `setting` or `service`,
`when`, `for` and `domains`.

**The network record** has a `service <image>` line for a package Jadpo runs,
and a `host <name>` line for each host granted to it. A new or changed
`service` line needs a person to accept `PackageChange.service_image`, and a
new `host` line `NetworkChange.host_added` ([Package
upgrades](18-records-and-manifest.md#package-upgrades)).

## A package's names, and watching a linked checkout
<!-- topic: package-names-and-linked-checkouts (was a-package-s-names-and-watching-a-linked-checkout) -->

### Names

- **A name needs to be unique only inside its package.** `Postcodes.uk.tidy`
  and an action of yours called `tidy` don't clash. Nor do
  `Postcodes.UkPostcode`, `ZipCodes.UkPostcode` and your own `UkPostcode`,
  which are three different types. Two declarations of one package with the
  same name are `semantic.duplicate_declaration`.
- **In your app, a bare name is always yours,** and `Postcodes.<name>` is
  always the package's. Returning one where the other is expected is
  `type.mismatch`. Failures work the same way: `fails
  Postcodes.InvalidPostcode` isn't `fails InvalidPostcode`.
- **Inside a package, a bare name is the package's own.**

### Watching a linked checkout

While `jadpo dev` or `jadpo test --watch` runs, it watches the checkout of a
linked package, and not the installed copy. You can run `jadpo package link` or
`unlink` meanwhile, and it follows. Problems are shown at the checkout's paths,
where you fix them.

## Two versions side by side, lazy loading and the package cache
<!-- topic: two-versions-side-by-side-lazy-loading-and-the-package-cache -->

### Two versions side by side

While you move from one major version of a package to the next, your app can
hold both.

- **Every name then has its version:** `Postcodes.v3.UkPostcode`,
  `Postcodes.v3.uk.parse(...)`. Without it, the error is
  `package.version_needed`. With only one version held, writing the version is
  `package.version_unneeded`, and the error comes with the edit that removes
  it.
- **`use packages/postcodes`** brings in both.
- **They are two separate packages.** Their types and failures are different,
  and each has its own line in the lock.
- **A connection names one version,** so two versions of a provider are two
  connections.
- **Commands need the version.** `jadpo package show`, `update`, `remove` and
  `unlink` ask for it (`cli.package_arguments`). `remove` refuses while your
  code uses that version (`install.in_use`).
- **Your wording of a package's messages** goes under a key with the version,
  `postcodes_v3: { }`, in place of `postcodes: { }` ([Packages' text in an
  app](10-configuration-and-time.md#packages-text-in-an-app)).

An installed package and your own integration with one name are never two
versions. That is `package.name_taken`.

### Only what you use is compiled

A resource of an installed package is compiled only when your code calls it.
Its types, failures and libraries always are, and so is all of your own
integration. Every file counts towards the digest, whether your app uses it or
not.

### The package cache

`jadpo check` remembers that an installed package had no problems, in
`~/.cache/jadpo/packages/<digest>/<compiler>` (or under `$XDG_CACHE_HOME`), and
doesn't check it again. A changed package or a different `jadpo` is checked
afresh, and a linked package is never remembered. The other commands check
every file.

### A connection's name

A connection can't have the name of one of your domains or libraries
(`semantic.duplicate_declaration`). It can share one with a package's library.

## How the OpenAPI importer reads a document
<!-- topic: how-the-openapi-importer-reads-a-document -->

This is the detail behind [Where packages come
from](#where-packages-come-from): what `jadpo package import openapi <file>`
reads, what it writes, and what it leaves for you or your agent to check.

It reads OpenAPI 3.0 and 3.1 as JSON, from a file on your machine, and fetches
nothing. YAML and Swagger 2.0 are refused, with what to do
(`cli.package_unreadable` and `cli.package_not_openapi`, in [Command-line
errors](14-tooling.md#command-line-errors)).

> Importing Smithy, Postman, HAR and `.d.ts` isn't built yet: each is
> `toolchain.not_built_yet`.

### What it writes

The package is always your app's own integration, in
`shared/providers/<name>/<version>/`. `--as AcmeCouriers.v1` names it.
Otherwise its name comes from the document's title, and its version from the
document's: `1.4.0` is `v1`, the date `2024-06-20` is `v2024_06_20`, and
anything else is `v1`.

| File | What is in it |
|---|---|
| `package.jadpo` | `Licence.proprietary` and `jadpo: "1.0"` |
| `provider.jadpo` | `Protocol.json_http`, the first full server address as `hosts: { live: }`, a `bearer` or `basic` credential scheme, and `imported:` with the document's path and digest |
| `resources/` | One `public` resource for each tag |
| `types/` and `failures/` | The ones the operations use, each `public`, in its own file |

### Operations

- **The resource** is the operation's first tag or, with none, the first fixed
  part of its path that isn't a version.
- **The name** is `list` or `create` on the resource's shortest path, and
  `get`, `update` or `delete` with one placeholder after it. A `PUT` beside a
  `PATCH` is `replace`. Any other operation takes its `operationId`.
- **The input** is the body's type. If there are placeholders or query
  parameters, it is `<Resource><Operation>Input`, which holds them and the
  body's fields. Header and cookie parameters, and a body that isn't JSON, are
  left out and listed.
- **The output** is the JSON body of the lowest `2xx` answer.

### What it can't know

OpenAPI doesn't say everything Jadpo needs. The importer writes the safe
choice, and lists it for you to check:

- every method but `GET` is `changes: true`, and none is `idempotent:`;
- there is no `idempotency:`, no `error_code:` and no sandbox host;
- each documented `4xx` is a failure read by its status alone, except `401`,
  `403`, `408` and `429`, which Jadpo handles itself. It is named after the
  status, such as `NotFound`, or `Refused418` for one with no name. You fill in
  the provider's text for it ([A provider's failures](#a-providers-failures)).

| Status | The failure's kind |
|---|---|
| `400`, `413`, `415`, `422` | `invalid_value` |
| `404`, `410` | `not_found` |
| `409`, `412`, `423` | `conflict` |
| Any other | `rejected` |

### Types

| In the document | In Jadpo |
|---|---|
| `date-time`, `date`, `duration` | `Instant`, `CalendarDate`, `Duration` |
| `email`, `uri`, `uuid`, `ipv4` and `ipv6`, `byte` | `Email`, `Url`, `Uuid`, `IpAddress`, `Bytes` |
| A list of ISO 4217 codes, or of ISO 3166-1 codes | `Currency`, `Country` |
| `integer`, `number`, `boolean` | `Int`, `Decimal`, `Bool` |
| An array | `List`, or `Set` with `uniqueItems` |
| An object with one kind of value | `Map<Text, V>` |
| Not `required`, or `nullable` | `?` |

- **Limits are kept:** `minLength`, `maxLength`, `pattern`, `minimum`,
  `maximum`, `minItems` and `maxItems`.
- **An object or enum inside another** is its own type, `<Parent><Field>`. A
  list's item with limits is `<Parent><Field>Element`.
- **A schema named like a built-in type** is `<Name>Type`, and listed.
- **Left out and listed:** `oneOf` or `anyOf` of several shapes, and an object
  of any fields.
- **Names** are the provider's in `lower_snake_case`. Where that changes the
  spelling, as with `collectAt`, the importer adds `wire_name:`. A variant
  can't be called `none`, so that one is `none_value`.

Some fields together make a standard type, such as an amount and a currency.
[Shape and name detection](#shape-and-name-detection) says how those are found,
and [Mapping imported types to standard
types](#mapping-imported-types-to-standard-types) has the whole order.

### A Jadpo app's document

A document whose operations have `x-jadpo-changes` came from a Jadpo app, and
is read exactly, with nothing to check. The version is always `v1`. The types,
failures, idempotency and `changes:` come from its `x-jadpo` fields, and there
is no host, so the connection gives `host:`.

- **Its events** become `public` events in `events/`, and the provider's
  `webhooks:` is filled in ([Receiving its events](#receiving-its-events)).
  Each payload is a type of its own, `<Event>Data`. An event with no schema,
  such as the audit entry, is left out and listed.
- **Its generated routes are left out,** and so is any route a person confirms
  with a passkey, since no package can call that.
- **An API that signs callers in only with a browser session** gets no
  credential, and that is listed.

### Importing again

- **Your corrections stay.** What the new document adds is added. What both
  have is kept as your file has it. What only your file has is kept, and
  listed. A file that can't be read is left alone, and listed. Only `imported:`
  always comes from the document.
- **Renaming a type is safe.** `renamed: { Booking: CourierBooking }` in
  `imported:` maps the document's name to yours. If you rename a type and don't
  write that line, the importer usually works it out, writes it, and lists it
  to check.

At the end, a summary says what was written, what a merge changed, and what is
left to check, each with what to do. `--json` gives the same.

## How provider calls are made
<!-- topic: how-provider-calls-are-made -->

This is the detail behind [Calling](#calling).

### An operation's keys

| Key | What it is |
|---|---|
| `method:`, `path:` | Required |
| `input:` | One of the package's object types. Without it the call takes nothing |
| `output:` | Without it the call gives nothing, and the answer isn't read |
| `changes:` | `true` by default, except for `GET` |
| `idempotent:` | `false` by default |
| `failures:` | The package's failures this operation can answer with |
| `wire_output:`, `decode:` | See [Wire encodings, decoders and retries](#wire-encodings-decoders-and-retries) |
| `source:`, `docs:`, `scope:`, `large_output:` | Read where they are used |

Any other key, or a mistake in one, is `package.operation_invalid`.

### How the input is sent

- **A placeholder in `path:`** takes the field of that name, escaped. A value
  that is empty, `.` or `..` is a fault, and nothing is sent.
- **A path may end in a fixed query,** such as Gemini's
  `streamGenerateContent?alt=sse`: `?name=value`, joined with `&`, in plain
  characters, with no placeholder.
- **The other fields** are the query of a `GET` or `DELETE`, and the body of
  any other method. In a query, a list repeats its key, and an object is its
  JSON.
- **A field that is `none` is left out,** at any depth, since some providers
  refuse `null`.

The package's `protocol:` decides how the body is written. The answer is always
JSON.

| `protocol:` | The body |
|---|---|
| `json_http`, `aws_json` | JSON |
| `form_http` | Form-encoded. An object's fields are `name[member]`, and a list's items `name[0]`, `name[1]`, as Stripe reads them |
| `multipart_http` | Parts. A field with `Bytes`, `FileContents` or a `File` is a file, and the rest are text |

### Who can call, and what a failure is

- **Only an action can call a provider,** in a domain the connection lists
  (`connection.domain_not_listed`). A function can't, and neither can a test,
  which calls an action with the provider faked.
- **An operation that lists failures needs `attempt` or `match`.** `attempt`
  maps each code to one of your failures, of the same kind
  (`failure.mapping_kind`). One you don't map, or one the operation doesn't
  declare, is a fault, so a package's failure never reaches your callers.
  `match` names the package's failures themselves.

### Whether it may be sent again

| The operation | After a failure that may have acted |
|---|---|
| Changes nothing | Sent again |
| `idempotent: true`, in a package with `idempotency:` | Sent again, with the same key |
| `idempotent: true`, in a package without | Sent again: repeating it does no harm |
| Any other change | Not sent again. If its outcome is unknown, it is held for an operator |

### How the key is made

The key is `jd1_` and 32 characters: the first 160 bits of a SHA-256, in
lower-case base32, cut to the package's `max_length:`. It is made from:

- the app's name;
- the environment: `live`, `sandbox`, or the address in `host:`;
- in a route, the caller's idempotency scope and the client's `Idempotency-Key`
  or, without one, the request's id;
- in a subscriber, the delivery's id. A sign-in email's attempt has a key of
  its own ([Built-in emails](16-built-in-services.md#built-in-emails));
- anywhere else, such as a schedule, a random value made once for that run;
- the step: which keyed call this is, counted from 1;
- a number that goes up only when the provider's `new_key_on:` answer asks for
  a new key.

So a rerun of the same work sends the same key ([Several changing calls through
a package](#several-changing-calls-through-a-package)).

### Where it is sent

- **Over HTTPS.** Plain HTTP goes only to this machine (`localhost`,
  `127.0.0.0/8` or `[::1]`), as in a test. A connection with any other address,
  or with no address or credential, is `misconfigured`, and nothing is sent.
- **For up to `timeout:`,** which is 3 seconds by default.
- **With these headers:** `Accept: application/json`, the body's
  `Content-Type`, `User-Agent: jadpo`, the credential, and the key in the
  header the package names.
- **With no trace context,** except to an app that `telemetry: { trusted_apps:
  }` names, which is sent `traceparent` ([Jadpo's own calls to the apps it
  trusts](16-built-in-services.md#jadpos-own-calls-to-the-apps-it-trusts)).

**Credential schemes** are `CredentialScheme.bearer`, `.header`, `.basic` (the
setting is `user:password`), `.aws_sigv4` and `.form_field`, which puts it last
in the body ([A credential in the body](#a-credential-in-the-body)). Any other
is `package.provider_invalid`.

**A placeholder in a host.** A host in `hosts:` can have one, as in
`"https://{project_ref}.supabase.co"`, filled from a `Text` setting the package
declares. The value must be one part of a host name: up to 63 letters, digits
and hyphens, not starting or ending with a hyphen. So no value can send a call
to another host. A wrong value is `misconfigured`, and a mistake in the
placeholder itself is `package.provider_invalid`. The network report shows the
filled host if the value is written in `app.jadpo`, and otherwise the pattern
and its setting.

### What each answer means

| Answer | What happens |
|---|---|
| `2xx` | Success, unless `failed_when:` marks it as a failure, whose code is at `error_code:` |
| A redirect | `misconfigured` |
| `401`, `403` | `misconfigured`, when the credential is a setting |
| `408`, `429`, or the package's `in_use:` code | `unavailable` |
| Any other `4xx` | The operation's failure that matches best ([A provider's failures](#a-providers-failures)), or a fault when none does. The package's `reused:` code, for a key sent with a different request, is a fault |
| `5xx`, no answer in time, a connection that broke after sending, or an answer over 10 MiB | It may have acted: `unavailable` if it can be sent again, and `outcome_unknown` if it can't |
| The request never left | `unavailable` |

**The provider's request ID.** If the package names `request_id_header:`, the
ID in each answer is kept on the call's span as `jadpo.provider.request_id`, so
you can quote it to their support. One that isn't 1 to 128 visible characters
isn't kept ([Trace context and request IDs from
outside](16-built-in-services.md#trace-context-and-request-ids-from-outside)).

### How the answer is read

- **From `output_at:`,** if the operation has one. Nothing there is a fault.
- **Fields the type doesn't have are ignored,** so a provider that adds some
  breaks nothing.
- **Only the fields your code reads are decoded,** so a changed field you don't
  use breaks nothing either.
- **A value that won't decode is a fault** naming the operation, the field and
  the rule, never the value.

**`wire_name:`** is the spelling wherever the type is written or read as JSON:
a call, `json.read`, `json.write` or an event. Only a provider package's types
can have one. It can't be empty or the same as the name, and no two members of
a type can share one (`package.wire_name_invalid`).

> OAuth client credentials aren't built yet.

## Wire encodings, decoders and retries
<!-- topic: wire-encodings-decoders-and-retries -->

This is the detail behind [Decoding](#decoding) and [Calling](#calling).

### Reading and writing each encoding

Every value read is checked against the field's own rules, and one outside them
is a fault naming the rule.

| `Wire.` | Holds | Details |
|---|---|---|
| `unix_seconds` | `Instant` | Reads a fraction to the millisecond, dropping finer places. Writes whole seconds |
| `unix_milliseconds` | `Instant` | |
| `iso_8601` | `Instant` | Reads any offset from UTC. Without it, only `Z` is read |
| `day_month_year` | `CalendarDate` | |
| `hours_minutes` | `LocalTime` | `00:00` to `23:59`. Sending a time with seconds is the fault `hours_minutes` |
| `seconds` | `Duration` | Reads up to three decimal places; more is the fault `format` |
| `milliseconds` | `Duration` | Whole numbers |
| `number`, `text` | `Int`, `Decimal`, a quantity, `Money` or `Bool` | On a `Bool`, `number` reads only `0` and `1`, and `text` only `true` and `false`, in any case. See also [a quantity in a named unit](#a-quantity-in-a-named-unit-unit) and [money in major units](#money-in-major-units) |
| `percent`, `decimal_fraction` | `Percentage` | Every place is read, and no trailing zeros are written |
| `comma_separated` | A list of single values | Sending an item with a comma in it is the fault `comma_separated` |
| `base64` | `Text` | As the Base64 of its UTF-8 |
| `json_text` | Any value | As JSON inside a string |
| `minor_units` | `Money` | Its type must fix its `currency:` |
| `xml_text` | A value | As the text of its XML element |

A `Decimal` that a provider sends as a JSON number, such as `2.50`, needs
`Wire.number`, because Jadpo's own form for one is text.

### Mistakes

`package.wire_invalid` covers:

- a `wire:` that isn't one of the sixteen, or doesn't suit the field's type;
- one outside a provider package, or beside `decode:` or `encode:`;
- `number` or `text` on a quantity with no `unit:`, or on money whose type
  doesn't fix its currency;
- a `unit:` of another kind, or where none belongs.

A value the encoding can't read is a fault naming the operation, the field and
the rule: `type`, `format`, `max` or `too_many_places`.

### Your own functions

- **On a field,** `decode:` and `encode:` come together, each a
  `library.function` in the package's own `libraries/`. `decode:` takes the
  value as sent and gives the field's type. `encode:` does the reverse, and
  can't fail. Anything else is `package.wire_invalid`.
  [Recordings](#recordings) check that the two agree.
- **On an operation,** `wire_output:` and `decode:` come together, with
  `output:` (`package.operation_invalid`). Jadpo reads the answer as
  `wire_output:`, its fields' encodings included, and gives all of it to
  `decode:`.
- **When one fails,** the fault names the field, or the failure's code, never
  the value.

### Which fields are decoded

If your code keeps the answer in a variable and only reads its fields, only
those fields are decoded and checked. Rules that compare several fields are
checked only when all the fields are read. An operation with its own `decode:`
is always read whole.

Numbers keep the digits the provider wrote. An answer with the same member
twice isn't JSON.

### `retry:`

| Key | Default | Limit |
|---|---|---|
| `attempts:` | 3 | 1 to 10 |
| `within:` | 30 seconds | 5 minutes |

A value outside these is `connection.value_invalid`.

- **What is sent again.** Any call that never left, or that the provider said
  it didn't act on (`408`, `429` or its `in_use:` code). A call that may have
  acted is sent again only if it changes nothing or has a key, and with the
  same key.
- **The wait** is random, up to 200 milliseconds, then 400, doubling each time.
  A `Retry-After` on a `408` or `429` is used in its place. A wait that would
  pass `within:` ends the retries.
- **In a test** there is no wait.

### `timed_out:`

Map `timed_out:` in the call's `attempt` to treat "no answer in time" apart
from other failures. The operation must be safe to send again, and yours must
be a failure of the kind `unavailable` (`failure.mapping_kind`). It is used
after the last try. You can map it on an operation with no failures of its own.

On an operation that changes something and has no key, it is
`failure.unknown_mapping`: you can't know whether it acted. That is
`outcome_unknown`.

### What reviewers see

The surface shows `wire_output X decode Y` beside an operation's output, and
`jadpo package show` says "sent as".

## Fakes and the development call log
<!-- topic: fakes-and-the-development-call-log -->

This is the detail behind [Tests and fakes](#tests-and-fakes) and [Provider
calls in development](#provider-calls-in-development).

### The generated answer

When nothing else is scripted, a fake answers with the simplest value that fits
the operation's output type:

| Type | Value |
|---|---|
| Text | `example`, or the shortest allowed |
| A number | The least allowed |
| An enum | Its first plain variant |
| A list or map | Empty |
| Anything optional | `null` |
| An instant or a date | Now |
| A UUID | A new one |

It is written as the provider would send it, and read back through the real
decoding. If a type has a rule no such value fits, such as a pattern, reading
it is a fault. Script the answer instead.

### Scripted answers

An answer can be:

- a value of the output type;
- one of the operation's failures, by its code;
- `unavailable`;
- `lost`: the request went and no answer came, which is `outcome_unknown` for a
  change without a key;
- `in_use`: the provider is still working on that key;
- `misconfigured`.

Each call takes the next answer. A subscriber that runs between a test's steps
takes from the same script. A call past the last answer fails the test
(`test.fake_exhausted`), and so does an answer that is never used
(`test.fake_unused`). A mistake in `fakes:` is `semantic.fake_invalid`.

### In `jadpo dev`

- **A call you let through** goes to the sandbox. Any other is faked.
- **A connection with a setting missing** stays faked whatever `sandbox:` says,
  and `jadpo dev` names the variables to set.
- **An environment set to `live`** stops `jadpo dev` starting, or reloading,
  with `cli.dev_start_failed`.
- **`development:`** takes only `sandbox:`, a list of the package's public
  operations and resources, each once (`connection.key_invalid`,
  `connection.value_invalid`).
- **`--sandbox`** takes `connection.resource` or
  `connection.resource.operation`, and **`--fake`** a connection
  (`cli.dev_arguments`).
- **`jadpo calls script`** takes a failure's code or one of the conditions
  above, but not a value. Each answers one call, oldest first.

### The call log

The log is `build/dev/calls.jsonl`, one call on a line, and keeps the last 500.
Each has its id (`call_31`), the time, the connection and operation, the
source, the request's id, how long it took, the request, the answer, and any
failure's code. Headers are never kept, since they hold the credential.

A call that `retry:` sent several times is one entry, for the last try. A
delivery's or a schedule's call has no request. File storage and other
capabilities aren't logged here.

## Shape and name detection
<!-- topic: shape-and-name-detection -->

Some of a provider's fields make a standard type only when taken together, such
as an amount and a currency. This is how the importer finds them, and which
fields it asks you to check. It is the detail behind layers 2, 3 and 6 of
[Mapping imported types to standard
types](#mapping-imported-types-to-standard-types). Layers 4 and 5 are in [The
scoped review and unconfirmed
operations](#the-scoped-review-and-unconfirmed-operations).

### What is mapped for you

The importer maps these when both fields are required, or both optional:

| In the document | In Jadpo |
|---|---|
| A whole number called `amount`, `value`, `cents`, `pence`, `minor` or `amount_minor`, beside `currency` or `currency_code` | `Money`, read from both |
| `lat` beside `lng` or `lon`, or `latitude` beside `longitude` | A `Point` called `location`, or `position` or `point` if that is taken |
| An object that is only an amount and a currency, already in Jadpo's form | `Money` |
| An object that is only a `start` and an `end`, both instants | `InstantRange` |

Any other object like a standard type is reported by `type.standard_exists`,
because your agent has to write how it is decoded.

### `wire_parts:`

The first two use `wire_parts:`, which names the member for each part of the
type ([Parts sent separately](#parts-sent-separately-wire_parts)). It works for
`Money`, `InstantRange`, `Point` and the other standard types sent as an object
with members.

- Name every part, once, as text. Don't add `wire:`, `decode:` or `encode:`
  (`package.wire_invalid`).
- Two such fields can share a member, but not with an ordinary field
  (`package.wire_name_invalid`).
- Outside the provider's requests and answers, the field is written in Jadpo's
  usual form.

### What you are asked to check

`package.standard_candidate` is a question about a field: is this really a
standard type? Say how the field is sent, or decline it with a reason. It
applies to a provider package's public objects.

| A field like this | May be |
|---|---|
| A whole number called `created`, `updated`, `deleted`, `expires`, `timestamp` or `time`, or ending `_at`, `_time` or `_timestamp` | An `Instant` |
| A whole number starting `amount_` or ending `_amount`, beside a currency | `Money` |
| A latitude and longitude that weren't mapped | A `Point` |
| Text called `email` or `email_address`, or ending `_email` | An `Email` |
| `to`, `from`, `cc`, `bcc` or `reply_to`, in an object with a `subject`, `cc` or `bcc` | An `Email`, or an `EmailWithName` for `Mary Somerville <mary@example.com>`, which needs `decode:` and `encode:` |
| `first_name`, `given_name` or `forename` | A `GivenName` |
| `last_name`, `family_name` or `surname` | A `FamilyName` |
| `phone`, `phone_number`, `telephone` or `msisdn`, or ending `_phone` | A `PhoneNumber` |

These names may also end a longer one, such as `billing_phone`.

**Free text may hold personal data.** You are asked to mark these `personal:`,
with what they may hold:

- an email's `subject`, `html`, `text` or `body`;
- a message's `content` or `text`, beside its `role`;
- a prompt's `prompt`, `system` or `instructions`, beside its `model`;
- a whole name in one field, such as `full_name`.

Then the package's facts can say which personal data it sends. A field that
already has `personal:`, or says how it is sent, is never asked about. Nor is
an installed package's, which is its publisher's to check.

### What the import shows

"Mapped by shape" lists each mapping from the first table. "To check" lists
each question, with what to do. `--json` has every mapping as `mapped`, with
`at`, `standard`, `by` and `from`.

This is the import of a payment provider's document, leaving out the questions
about its sandbox host and failures:

```text
$ jadpo package import openapi tidepay.json
✓ Imported tidepay.json into shared/providers/tidepay/v2024_06_20
    package     Tidepay.v2024_06_20
    read        from its schemas
    resources   charges
    operations  1
    types       3
    standard    4 by shape

Mapped by shape
  Charge.amount  Money, read from `amount` and `currency`
  Charge.fee     Money, sent as the standard type
  Charge.window  InstantRange, sent as the standard type
  Shop.location  Point, read from `lat` and `lng`

To check
  May be `Money` in minor units, its currency in `currency`: check the
  provider's documentation, then make it `Money` read from both with
  `wire_parts:`, or decline `package.standard_candidate` with the reason
  (agent)
    Charge.amount_refunded

  May be an `Instant` sent as whole seconds: check the provider's
  documentation, then make it `Instant { wire: Wire.unix_seconds }`, or
  decline `package.standard_candidate` with the reason (agent)
    Charge.created

✓ imported  1 operation · 3 types · 4 to check

→ jadpo check  checks the package with the app
```

## Recordings
<!-- topic: recordings -->

A recording is a provider's real answer to one operation, with its plain values
replaced by placeholders. It is kept in the package as
`recordings/<resource>.<operation>.json`, and lets Jadpo check the decoding
without calling the provider.

### Making one

`jadpo package record <connection> <resource>.<operation>` calls the sandbox
through one of your app's connections, and saves the answer. If the operation
takes an input, give it as JSON with `--input`.

- **It records into** your app's own integration, or the checkout of a linked
  package. An installed package is refused (`recording.refused`).
- **It sends nothing** if the connection is `live`, or its credential,
  environment or address isn't set.
- **Recording again** is a new request, with a new key.
- **If the provider refuses, doesn't answer, or sends something that won't
  decode,** the file stays as it was.

### What is in one

Only the members the output type declares are kept. Each plain text or number
becomes a placeholder such as `"{Text}"`, `"{Instant}"` or `"{Int}"`, so no
personal data or account detail is committed.

Some values are kept as sent, because the decoding needs them or they say
nothing about anyone:

- booleans, `null`, an enum's spellings and a map's keys;
- a field with `wire:`, or with its own `decode:` and `encode:`;
- the members that `wire_parts:` names;
- the whole answer of an operation with `wire_output:`;
- a value whose type has a rule no made-up value would fit, such as a pattern.

So check those before you commit a recording.

### How they are used

- **`jadpo test` reads every recording** of your app's own integrations, as a
  test called `<resource>.<operation>'s recording decodes`, of the kind
  `recording` ([Kinds of test](13-testing.md#kinds-of-test)). It decodes the
  whole answer. A recording whose operation doesn't exist fails.
- **It checks each field's `decode:` and `encode:`.** Decoding a value and
  encoding it again must give back what was recorded
  (`test.round_trip_failed`).
- **`jadpo dev` answers from it** when nothing is scripted, with new values in
  the placeholders. Tests don't, so they never depend on a recording.
- **The publishing bar** counts them in its `decoders` row.

### When the operation has no `output:` yet

The type can be written from the answer. `jadpo package record` makes
`<Resource><Operation>Output`, and a type for each object inside, as the
importer would, and adds `output:` to the operation.

One answer shows less than a description does, so what it only suggests is
listed to check:

| In the answer | Written as |
|---|---|
| Text that looks like an instant, a date or a UUID | `Instant`, `CalendarDate` or `Uuid` |
| `null` | Optional `Text` |
| An empty list | A list of `Text` |
| A member only some items of a list have | Optional |
| A list with several kinds of item | Left out |

If no type can be written, or the types can't read the answer, nothing is
written or recorded (`recording.failed`). An existing name is never used for a
new type.

Here is one:

```text
$ jadpo package record couriers bookings.create --input '{"postcode": "N1 9GU"}'
✓ Recorded `couriers.bookings.create` from the sandbox
    sent    POST https://sandbox.acme-couriers.example/v1/bookings
    output  written from the answer, 1 type
    answer  decodes as BookingsCreateOutput
    values  4 placeholders
    file    shared/providers/acme_couriers/v1/recordings/bookings.create.json

Written from the answer
  shared/providers/acme_couriers/v1/resources/bookings.jadpo
  shared/providers/acme_couriers/v1/types/bookings_create_output.jadpo

To check
  Read as `Instant` from how its value is written: check the provider's
  documentation, then keep it or make it `Text` (agent)
    BookingsCreateOutput.collect_at

  Sent as `null`, so written as optional `Text`: check its type against the
  provider's documentation (agent)
    BookingsCreateOutput.note

✓ operation recorded  AcmeCouriers.v1 bookings.create · confirmed · 1 type written · 2 to check

→ jadpo check  shows what to review in the types written
```

## The scoped review and unconfirmed operations
<!-- topic: the-scoped-review-and-unconfirmed-operations -->

After an import, someone has to check that each type means what the provider
meant. You check only the types your app uses. This is the detail behind layers
4 and 5 of [Mapping imported types to standard
types](#mapping-imported-types-to-standard-types).

### Reviewing types

- **Which types.** Those that the operations your actions call take or give,
  and any types inside them. The list is worked out again on every check, so it
  follows your code. Failures aren't in it, and neither are calls made only
  from tests.
- **Marking one as reviewed.** Add it to `reviewed:`, which is inside
  `imported:` in `provider.jadpo`. A package written by hand has no
  `imported:`, so its `reviewed:` goes directly in `provider { }`. A type that
  isn't the package's own, or is listed twice, is `package.provider_invalid`.
- **Importing again.** A type that gains a member leaves the list, and the
  summary shows it under "To review again".

Every type starts unreviewed.

### Confirming operations

A call to an operation with no recording is listed as "Not yet confirmed".
Confirm it with `jadpo package record` ([Recordings](#recordings)).

### Neither stops your app

`jadpo check` lists both once everything else passes. It also writes them to
`build/report/providers.md` and `.json`, for `jadpo approval`. The import's own
summary lists them too, and `--json` has them as `review` and `again`.

They cover only the packages in `shared/providers/`. An installed package was
reviewed and recorded by its publisher.

### Publishing needs every type reviewed

The publishing bar's `reviewed` row looks at all the public types of a provider
package, since any of them may reach another app. One that isn't reviewed is
`publish.type_unreviewed`.

## How webhooks are received
<!-- topic: how-webhooks-are-received -->

This is the detail behind [Webhooks as events](#webhooks-as-events). See also
[Webhook replies, handshakes and further signature
schemes](#webhook-replies-handshakes-and-further-signature-schemes) and [How
queues are received](#how-queues-are-received).

### The route

It is `POST <prefix>/<connection>`. The prefix is the one your app's `webhooks`
API declares, or `/webhooks` if it declares none. A route of yours at the same
path is `route.path_overlap`.

If you declare a `webhooks` API, each webhook is in its record and its OpenAPI
document. Otherwise only `jadpo routes` lists them.

### What each request gets

| Answer | When |
|---|---|
| `204` | The event was kept, was a repeat, or is of a type the package doesn't declare. Your subscribers run afterwards |
| `400 invalid_request` | The body isn't JSON, or has no id, type or readable time |
| `401 unauthenticated` | The signature doesn't match. The answer doesn't say why; the log does (`unsigned`, `stale`, `mismatch` or `no secret`) |
| `413 request_too_large` | The event is over 64 KB ([Limits and runtime faults](12-jobs-and-events.md#limits-and-runtime-faults)) |
| `422 invalid_input` | A field can't be read. The provider will send it again, which gives you time to fix the package |
| `503 unavailable` | The database can't be reached, so nothing was kept, and the provider sends it again |

Every request counts against its address's rate limit.

### How signatures are checked

The signature is checked against the body exactly as sent, with the
connection's secret, and with the previous secret while you are changing it. A
signed time more than five minutes out, either way, is refused.

| Scheme | What is checked |
|---|---|
| `stripe` | `Stripe-Signature: t=<seconds>,v1=<hex>`, over `<t>.<body>` |
| `standard_webhooks` | `webhook-id`, `webhook-timestamp` and `webhook-signature`, or Svix's `svix-` headers, over `<id>.<timestamp>.<body>`. The key is the Base64 after `whsec_` in the secret, or the secret as written without that |
| `hmac_sha256` | The header that `header:` names, as hex or Base64, with or without `sha256=`. It has no time, so an old one isn't refused |
| `basic` | `Authorization: Basic`. The secret is `user:password` |

### How an event is read

- **The id** is the text or whole number at `event_id:`, and the type is the
  text at `event_type:`.
- **The fields** are read as a provider's answer is, with `wire_name:`, `wire:`
  and `decode:`. Members you don't declare are ignored.
- **`occurred_at: Instant`** is on every event of a package with `webhooks:`,
  with no `wire_name:` or `wire:` (`package.wire_invalid`). Jadpo fills it from
  the place `webhooks: { occurred_at: }` names, as whole seconds or RFC 3339
  text; else the signature's time; else the time of arrival.
- **Each event has its own `wire_name:`,** different from every other in the
  package (`package.wire_name_invalid`).

### Keeping it once

The provider's id, the event and its deliveries are saved together. An id that
was already saved is a repeat: it gets `204`, and nothing happens. Ids are kept
for 30 days, longer than any provider retries.

The event is kept in the database that `events: { store: }` names, or in your
only one. If there is none, or several and none is named, that is
`event.store_required`.

If the package names `webhooks: { request_id_header: }`, the provider's request
ID is kept on the request's span ([Trace context and request IDs from
outside](16-built-in-services.md#trace-context-and-request-ids-from-outside)).

### The connection's `webhooks:`

It takes `secret:`, a secret setting (`connection.key_missing` without it,
`connection.value_invalid` for another kind), and `replies:`. On a package that
receives no webhooks it is `connection.key_invalid`. If no connection gives a
secret, the package receives nothing.

An event that isn't `public` is kept, but only the package's own subscribers
hear it ([Package subscribers and recipes in
`sample/`](#package-subscribers-and-recipes-in-sample)). Subscribing to one
from your app is `package.not_public`.

## The Cloudflare Queues driver
<!-- topic: the-cloudflare-queues-driver -->

On Cloudflare Workers, your app can receive a Cloudflare queue, or publish its
events to one, with a built-in driver. Cloudflare hands messages to the Worker
in batches, and each becomes its event, as with any queue ([Queues](#queues)):

```jadpo fragment
// app.jadpo
connections: {
    warehouse_queue: {
        driver: Driver.cloudflare_queues
        queue: "warehouse-events"
        dead_letter_queue: "warehouse-events-dead"
    }
}
```

### Receiving from a Cloudflare queue

- **`queue:`** is the queue's name in Cloudflare. **`dead_letter_queue:`** is
  another queue, where Cloudflare puts a message once its retries are used up,
  so none is lost. Both are required, and written out: lower-case letters,
  digits and dashes, at most 63.
- **Each queue belongs to one connection,** and so does each dead-letter queue
  (`connection.value_invalid`).
- **There is no `domains:`,** because only `receiving:` and `publishing:` use
  the connection.

**A message is acknowledged** once its event is saved, if it is a repeat, or
once it is held for an operator because it can't be read.

**A message is retried** only when the Worker can't take it now: it is
starting, a deploy is changing the database, or the database can't be reached.
The wait is 10 seconds, doubling up to an hour, for 30 tries, which is about 22
hours. That is longer than a deploy takes, and inside the 24 hours that
Workers' Free plan keeps a message. Each batch with a retry logs
`queue.retried`, with the queue, how many and why (`not_started`,
`not_received` or `store_unavailable`).

**A message that runs out of retries** goes to the dead-letter queue. The
Worker reads that too, and holds each message as `dead_lettered`. `jadpo
deliveries` lists them, and `jadpo deliveries retry` has one read again.

`jadpo build` writes the consumers into the Wrangler file for you: batches of
10, waiting at most 5 seconds.

### Publishing to a Cloudflare queue

Give `queue:` alone, since whoever receives the queue has its dead-letter queue
(`connection.key_invalid`). Each event is sent after your action commits
([Publishing events outward](12-jobs-and-events.md#publishing-events-outward)):

```jadpo fragment
// app.jadpo
connections: {
    partner_queue: {
        driver: Driver.cloudflare_queues
        queue: "parcel-events"
    }
}
publishing: {
    partner_queue: {
        events: [ParcelPacked]
    }
}
```

The message is the event's JSON. `jadpo build` writes the producer into the
Wrangler file, with a binding named after the connection in capitals,
`PARTNER_QUEUE`.

An app can't publish to a queue it receives, since its own events would come
back (`publishing.invalid`).

### Only on Workers

A native deployable that runs `Trigger.subscribers` is refused this driver
([Targets](#targets)). A native server uses a package over Cloudflare's HTTP
API instead. It can still retry messages that an operator is holding.

## The Kafka driver
<!-- topic: the-kafka-driver -->

A native server can receive a Kafka topic as events, and publish its events to
one. Here a shop reads the warehouse's topic, and publishes its own parcels to
another:

`app.jadpo`:

```jadpo check project=kafka-topics file=app.jadpo
use shipping/events { ParcelShipped }
use stock/events { OrderShipped }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        warehouse_events: {
            driver: Driver.kafka
            brokers: config.kafka_brokers
            topic: "warehouse-events"
            group: "shop"
            credential: {
                mechanism: SaslMechanism.scram_sha_512
                username: config.kafka_username
                password: config.kafka_password
            }
        }
        parcels: {
            driver: Driver.kafka
            brokers: config.kafka_brokers
            topic: "parcels"
            credential: {
                mechanism: SaslMechanism.scram_sha_512
                username: config.kafka_username
                password: config.kafka_password
            }
        }
    }
    events: {
        store: main
    }
    receiving: {
        warehouse_events: {
            id_at: "message_id"
            events: [OrderShipped]
        }
    }
    publishing: {
        parcels: {
            events: [ParcelShipped]
        }
    }
}
```

`config.jadpo`:

```jadpo check project=kafka-topics file=config.jadpo
config {
    /// The cluster's brokers, `host:port` separated by commas.
    kafka_brokers: Text
    kafka_password: Text {
        secret: true
    }
    kafka_username: Text
    main_url: PostgresUrl
}
```

```jadpo check project=kafka-topics file=domains/stock/events/order_shipped.jadpo hidden
/// An order left the warehouse.
type OrderShipped = Event {
    wire_name: "order.shipped"
    order: Text {
        max_length: 12
    }
}
```

```jadpo check project=kafka-topics file=domains/shipping/events/parcel_shipped.jadpo hidden
/// A parcel left the depot.
public type ParcelShipped = Event {
    wire_name: "parcel.shipped"
    tracking_code: Text {
        max_length: 20
    }
}
```

```jadpo check project=kafka-topics file=domains/shipping/entities/shipment.jadpo hidden migrate=initial
/// A parcel that has left the depot.
entity Shipment {
    id: Uuid
    tracking_code: Text {
        max_length: 20
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

| Line | What it does |
|---|---|
| `brokers: config.kafka_brokers` | Where to start: `host:port`, separated by commas |
| `topic: "warehouse-events"` | The one topic this connection uses |
| `group: "shop"` | The consumer group your app's servers read it as. Needed for receiving |
| `mechanism: SaslMechanism.scram_sha_512` | How to sign in |
| `id_at: "message_id"` | Where in the message its id is, so repeats can be dropped |

### The connection to Kafka

- **`brokers:`** uses port 9092 when you give none, and is only where the
  driver starts. The cluster says where the rest are.
- **`topic:` and `group:`** are 1 to 249 letters, digits, `.`, `_` and `-`.
- **`credential:`** has a `mechanism:` (`SaslMechanism.plain`, `scram_sha_256`
  or `scram_sha_512`), a `username:`, and a `password:` that is a `secret:
  true` setting. SCRAM never sends the password. PLAIN does, so it needs TLS,
  except to this machine.
- **TLS** works as a database's does ([PostgreSQL over
  TLS](05-data.md#postgresql-over-tls)). Give `authority:`, a `Certificate`
  setting, for a private authority such as Aiven's. Use `tls: false` only for
  brokers on a private network that have none; the network report shows it.
  Client certificates aren't supported.

Mistakes are `connection.key_missing`, `connection.key_invalid` and
`connection.value_invalid`.

### Receiving from Kafka

- **Your servers share the topic's partitions.** Each server is a member of the
  group. When one stops, the others take over its partitions.
- **It starts** from the group's saved position, or from the earliest message
  Kafka still has.
- **It reads** ten messages at a time, at least every 10 seconds, in each
  partition's order. The body is the record's value, as UTF-8. The key and
  headers aren't read.
- **The position moves on only once a message is dealt with:** its event is
  saved, it is a repeat, or it is held for an operator because it can't be
  read. So each message arrives at least once, and repeats are dropped by id.
- **If the database can't take a message,** its partition waits there, and the
  others carry on.
- **There is no dead-letter topic,** since Kafka keeps messages whether or not
  they are read. If a message waits longer than Kafka keeps it, reading starts
  again from the earliest one left.
- **Messages from a cancelled Kafka transaction are skipped.** All of Kafka's
  compression formats are read.

[How queues are received](#how-queues-are-received) has what is the same for
every queue.

### Publishing to Kafka

Each event is one record: its key is the event's id, and its value `{"id": "…",
"type": "parcel.shipped", "data": {…}}`, as a webhook sends ([Publishing events
outward](12-jobs-and-events.md#publishing-events-outward)). It is done once
every replica in sync has it.

If a broker can't take it now, or doesn't answer, it is tried again with the
same id. A refused credential, certificate or permission is `misconfigured`,
and any other refusal, such as a record that is too large, is `refused`.

### Where the Kafka driver runs

- **Only natively.** A Worker doesn't stay alive between messages, so a
  deployable for Workers is refused (`deployable.target_unsupported`,
  [Targets](#targets)). Receive the topic in a native deployable, or bring it
  to a Cloudflare queue.
- **`jadpo dev` and tests need no broker.** `jadpo dev` logs what it would
  publish, and a test catches it.

### An error to know

Receiving without a `group:` is `connection.key_missing`:

```jadpo check project=e-kafka-group file=config.jadpo hidden
config {
    kafka_brokers: Text
}
```

```jadpo check project=e-kafka-group file=domains/stock/events/order_shipped.jadpo hidden
/// An order left the warehouse.
type OrderShipped = Event {
    wire_name: "order.shipped"
    order: Text {
        max_length: 12
    }
}
```

```jadpo check project=e-kafka-group file=app.jadpo expect=connection.key_missing
use stock/events { OrderShipped }

application {
    connections: {
        warehouse_events: {
            driver: Driver.kafka
            brokers: config.kafka_brokers
            topic: "warehouse-events"
        }
    }
    receiving: {
        warehouse_events: {
            id_at: "message_id"
            events: [OrderShipped]
        }
    }
}
```

```text output
error: `warehouse_events` doesn't say which consumer group reads its topic
 --> app.jadpo:12:9
   |
12 |         warehouse_events: {
   |         ^^^^^^^^^^^^^^^^ no `group:`
  reason: Kafka hands each of a topic's partitions to one member of a consumer group and keeps the group's offsets, so the app's servers share the topic's messages and pick up where they left off: a connection `receiving:` reads gives `group:`, the group's name.
  next: Add `group:` to `warehouse_events` in `connections:`, such as `group: "shop"` (agent)
  rule: connection.key_missing
  help: https://jadpo.dev/docs/errors/connection.key_missing

check failed: 1 error, 3 files
```

## The WebSocket driver
<!-- topic: the-websocket-driver -->

Use this driver when your app keeps a socket open to a device or another
server. What the other side sends becomes your events, and your events go to it
as they happen.

Here a hub on the local network reports each button pressed, and takes commands
to switch a light:

`app.jadpo`:

```jadpo check project=websocket-hub file=app.jadpo
use devices/events { ButtonPressed, LightCommanded }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        hall_hub: {
            driver: Driver.websocket
            address: config.hall_hub_address
            private_network: true
            authority: config.hall_hub_certificate
            credential: {
                bearer: config.hall_hub_token
            }
        }
    }
    events: {
        store: main
    }
    receiving: {
        hall_hub: {
            type_at: "type"
            id_at: "id"
            events: [ButtonPressed]
        }
    }
    publishing: {
        hall_hub: {
            events: [LightCommanded]
            expires_after: 30s
        }
    }
}
```

`config.jadpo`:

```jadpo check project=websocket-hub file=config.jadpo
config {
    /// The hub's socket, such as `wss://hall-hub.lan:8443/events`.
    hall_hub_address: Url
    /// The certificate the hub signs its own with.
    hall_hub_certificate: Certificate
    hall_hub_token: Text {
        secret: true
    }
    main_url: PostgresUrl
}
```

```jadpo check project=websocket-hub file=domains/devices/events/button_pressed.jadpo hidden
/// A button on the hub was pressed.
public type ButtonPressed = Event {
    wire_name: "button.pressed"
    button: Text {
        max_length: 40
    }
}
```

```jadpo check project=websocket-hub file=domains/devices/events/light_commanded.jadpo hidden
/// A light is to be switched.
public type LightCommanded = Event {
    wire_name: "light.commanded"
    lamp: Text {
        max_length: 40
    }
    on: Bool
}
```

```jadpo check project=websocket-hub file=domains/devices/entities/lamp.jadpo hidden migrate=initial
entity Lamp {
    id: Uuid
    name: Text {
        max_length: 40
    }
    on: Bool

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

| Line | What it does |
|---|---|
| `private_network: true` | The hub is on the house's own network, not the internet |
| `authority: config.hall_hub_certificate` | Trusts the certificate the hub made for itself |
| `type_at: "type"` | Which event a message is |
| `id_at: "id"` | The message's id, so repeats can be dropped |
| `expires_after: 30s` | A command not sent within 30 seconds is dropped |

`ButtonPressed` and `LightCommanded` are events of your app's, each with its
`wire_name:` ([Queues, through
`receiving`](12-jobs-and-events.md#queues-through-receiving)).

### The connection

- **`address:`** is a `wss://` address, from a `Url` setting or written out.
  `ws://`, with no TLS, is only for this machine, or for a private network with
  `tls: false`. The address is in [the network report](#the-network-report).
- **`private_network: true`** makes Jadpo connect only to private addresses.
  That includes the shared range Tailscale uses, and never a link-local
  address, where a cloud's metadata service is. Without it, Jadpo connects only
  to public addresses. This machine can be reached either way.
- **TLS** works as a database's does ([PostgreSQL over
  TLS](05-data.md#postgresql-over-tls)). Give `authority:`, a `Certificate`
  setting, for a device that signs its own certificate. `tls: false` is for a
  device that has no TLS, and needs `private_network: true`. The network report
  then says `without TLS`, because anyone on that network can read everything
  sent, the credential included.
- **`credential:`** is sent once, as the socket opens: `bearer:`, a `secret:
  true` setting, or `username:` and `password:`. A device that wants it in a
  first message, or in its address, needs a package of its own.
- **`protocol:`** asks for a subprotocol, for a device that needs one. If the
  device doesn't agree, the connection is `misconfigured`.

Mistakes are `connection.key_missing`, `connection.key_invalid` and
`connection.value_invalid`. This connection has no TLS and isn't on a private
network:

```jadpo check project=e-websocket-plain file=config.jadpo hidden
config {
    hall_hub_address: Url
}
```

```jadpo check project=e-websocket-plain file=app.jadpo expect=connection.key_invalid
application {
    connections: {
        hall_hub: {
            driver: Driver.websocket
            address: config.hall_hub_address
            tls: false
        }
    }
}
```

```text output
error: `hall_hub` goes without TLS off a private network
 --> app.jadpo:6:13
  |
6 |             tls: false
  |             ^^^ `tls: false` without `private_network: true`
  reason: `tls: false` is for a device on a private network that offers no TLS: what the socket carries, its credential included, then crosses the network as it is, so it is never sent that way across the Internet.
  next: Add `private_network: true` if the device is on a private network, or remove `tls: false` (human)
  rule: connection.key_invalid
  help: https://jadpo.dev/docs/errors/connection.key_invalid

check failed: 1 error, 2 files
```

### Receiving

Each text frame is one message, read as a queue's is ([How queues are
received](#how-queues-are-received)). Leave out `id_at:` for a device that
sends no id, but then a repeat can't be told apart.

- **Messages are kept one at a time, in order,** and then go to your subscribers.
- **What can't be read is held for an operator:** a frame that isn't JSON, a
  binary frame, a type that isn't listed, or a message that doesn't fit its
  event. `jadpo deliveries` lists, retries and dismisses them.
- **A message can be lost.** A socket gives no receipt, so if the server stops
  before it has kept a message, the device doesn't know to send it again. If
  only the database is away, Jadpo stops reading and the device waits.
- **A frame over 64 KiB** closes the socket, with code 1009, and Jadpo connects
  again.

### Publishing

Each event is one text frame, the same as a webhook's body: `{"id": "…",
"type": "light.commanded", "data": {…}}` ([Publishing events
outward](12-jobs-and-events.md#publishing-events-outward)). An app you trust
also gets `traceparent`, after `data`.

- **Written counts as sent.** If the connection breaks just after, the event
  isn't sent again.
- **While the socket is down,** events wait and are tried again, with the same id.
- **`expires_after:`** is required, and at most 24 hours. A command to open a
  door or start a heater can do harm if it arrives an hour late. One that isn't
  sent in time fails as `expired`
  ([`publishing.invalid`](../errors/publishing.invalid.md)).
- **Events may arrive out of order,** so put in each one what the device needs
  to tell old from new.
- **For a device with its own names and values,** list a package's public event
  as `Package.Event`. It is written with the package's `wire_name:` and
  `wire:`, as [the MQTT driver](#the-mqtt-driver)'s commands are. The event
  needs a `wire_name:` of its own (`publishing.invalid`).

### Staying connected

- **One server holds the socket,** so messages aren't kept twice. If it stops,
  another takes over within ten seconds.
- **Reconnecting** waits one second, doubling to a minute, with some randomness
  so that a hub isn't met by every app at once. Each closing and failed try is
  logged. `/health/ready` lists the connection as `connected` or
  `reconnecting`, and doesn't fail because of it.
- **Jadpo sends a ping every 30 seconds,** and reconnects if it hears nothing
  for 90.
- **A refused credential, certificate or subprotocol** is logged as
  `misconfigured`. Jadpo keeps trying, once a minute, since someone may reset
  the device.

### Where it runs

- **Only natively.** A deployable for Workers is refused
  (`deployable.target_unsupported`, [Targets](#targets)).
- **`jadpo dev` and tests open no socket.** `jadpo dev` logs what it would
  publish, and a test catches it. To test what a device sends, emit the event
  in the test.

## The MQTT driver
<!-- topic: the-mqtt-driver -->

Many devices in houses and buildings send messages through an MQTT broker on
the local network. Some do it themselves, as with Tasmota, ESPHome and Shelly,
and some through a bridge such as Zigbee2MQTT. With this driver your app
receives those messages as events, and publishes events to the topics devices
read.

Here the app reads whether each Shelly plug is on, and switches plugs:

`app.jadpo`:

```jadpo check project=mqtt-plugs file=app.jadpo
use devices/events { PlugCommanded, PlugSwitched }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        broker: {
            driver: Driver.mqtt
            address: config.broker_address
            private_network: true
            authority: config.broker_certificate
            client_id: config.broker_client_id
            credential: {
                username: config.broker_username
                password: config.broker_password
            }
        }
    }
    events: {
        store: main
    }
    receiving: {
        broker: {
            topics: {
                "shellies/{device}/relay/0": {
                    events: [PlugSwitched]
                    payload_field: "state"
                }
            }
        }
    }
    publishing: {
        broker: {
            topics: {
                "shellies/{device}/relay/0/command": {
                    events: [PlugCommanded]
                    payload_field: "state"
                }
            }
            expires_after: 30s
        }
    }
}
```

`config.jadpo`:

```jadpo check project=mqtt-plugs file=config.jadpo
config {
    /// The broker, such as `mqtts://broker.lan:8883`.
    broker_address: Url
    /// The certificate the broker's own is signed with.
    broker_certificate: Certificate
    /// The name the broker knows this deployment by.
    broker_client_id: Text
    broker_password: Text {
        secret: true
    }
    broker_username: Text
    main_url: PostgresUrl
}
```

`domains/devices/events/plug_switched.jadpo`:

```jadpo check project=mqtt-plugs file=domains/devices/events/plug_switched.jadpo
use devices/types { PlugState }

/// A plug reported whether it is on.
type PlugSwitched = Event {
    wire_name: "plug.switched"
    device: Text {
        max_length: 64
    }
    state: PlugState
}
```

`domains/devices/events/plug_commanded.jadpo`:

```jadpo check project=mqtt-plugs file=domains/devices/events/plug_commanded.jadpo
use devices/types { PlugState }

/// The app asked a plug to switch.
public type PlugCommanded = Event {
    wire_name: "plug.commanded"
    device: Text {
        max_length: 64
    }
    state: PlugState
}
```

`domains/devices/types/plug_state.jadpo`:

```jadpo check project=mqtt-plugs file=domains/devices/types/plug_state.jadpo
/// Whether a plug's relay is closed.
public type PlugState = Enum {
    on
    off
}
```

```jadpo check project=mqtt-plugs file=domains/devices/entities/plug.jadpo hidden migrate=initial
entity Plug {
    id: Uuid
    device: Text {
        max_length: 64
    }

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

| Line | What it does |
|---|---|
| `client_id: config.broker_client_id` | The name the broker knows this deployment by |
| `"shellies/{device}/relay/0": {` | The topic to listen to. `{device}` puts that part of the topic in the event's `device` |
| `payload_field: "state"` | The whole message is one value, for this field |
| `"shellies/{device}/relay/0/command": {` | The topic to publish to, filled from the event's `device` |
| `expires_after: 30s` | A command not sent within 30 seconds is dropped |

A plug called `hall-lamp` publishes `on` to `shellies/hall-lamp/relay/0`. The
app gets `PlugSwitched`, with `device` `hall-lamp` and `state` `PlugState.on`.

When an action emits `PlugCommanded` for `hall-lamp` with `PlugState.off`,
Jadpo publishes `off` to `shellies/hall-lamp/relay/0/command`.

### The connection

- **`address:`** is an `mqtts://` address, from a `Url` setting or written out,
  with port 8883 by default. `mqtt://`, with no TLS and port 1883, is only for
  this machine, or for a private network with `tls: false`.
- **`private_network: true`** makes Jadpo connect only to private addresses, as
  for [the WebSocket driver](#the-websocket-driver). Without it, only to public
  ones.
- **TLS** works as a database's does ([PostgreSQL over
  TLS](05-data.md#postgresql-over-tls)). Give `authority:`, a `Certificate`
  setting, for a certificate you signed yourself. `tls: false` needs
  `private_network: true`, and [the network report](#the-network-report) then
  says `without TLS`, because anyone on that network can read the password and
  every message. Client certificates aren't supported.
- **`client_id:`** is required: 1 to 64 letters, digits, `-` and `_`. Give each
  deployment its own, such as one for staging and one for production. When two
  use the same name, the broker disconnects the older.
- **`credential:`** has `username:`, and `password:`, a `secret: true` setting.
  Leave it out if the broker takes anyone.
- **`version:`** is `MqttVersion.v5` or `MqttVersion.v3_1_1`. Without it, Jadpo
  uses 5, and 3.1.1 if the broker doesn't speak 5 ([MQTT 5 and
  3.1.1](#mqtt-5-and-311)).

Mistakes are `connection.key_missing`, `connection.key_invalid` and
`connection.value_invalid`.

### Receiving

`topics:` says which event the messages on each topic are. A topic filter is
written as in MQTT: `/` between levels, `+` for any one level, and `#`, at the
end, for any number of levels. As in MQTT, a filter that starts with a wildcard
doesn't match topics that start with `$`, so write `$SYS/#` in full.

- **`{device}`** matches one level, as `+` does, and puts it in the event's
  field of that name. If the message has a member with the same name, the
  topic's value is used.
- **`events:`** usually has one event. For topics with several kinds of
  message, list them and give `type_at:`, the member with the type, which is
  matched with each event's `wire_name:`.
- **`id_at:`** names the member with the message's id, for a device that sends
  one. Without it, Jadpo tells repeats by how the broker sends them again
  ([Repeats](#repeats)).
- **`payload_field:`** is for a device that sends one bare value, such as
  Tasmota's `ON`, Shelly's `on` or ESPHome's `21.5`. It names the field the
  value goes in. Any other required field must come from the topic, and
  `type_at:` and `id_at:` can't be used with it.
- **`qos:`** is 0, 1 or 2, and 1 by default: each message arrives at least once
  ([Quality of service](#quality-of-service)).
- **`retained: false`** skips the last message a broker keeps for each topic,
  which it otherwise sends first ([Retained messages](#retained-messages)).

**How a value is read.** A JSON object fills the event's fields, and members
you don't declare are ignored. A bare value, or a level of the topic, goes as
it is to a field that is text, such as a `Text`, an enum or a field with `wire:
Wire.text`. For any other field it is read as JSON, so `21.5` is a number and
`true` a `Bool`. That is why `on` reads as `PlugState.on`, and `ON` needs an
enum with `wire_name: "ON"`.

An empty message is how MQTT deletes a retained one, so it isn't an event.

#### A sensor that sends numbers

A package for a device can turn its bare numbers into the right types, with
[the built-in encodings](#the-built-in-encodings-wire). Zigbee2MQTT publishes
each sensor to `zigbee2mqtt/<name>`, as `{"temperature": 21.5, "humidity": 48,
"battery": 85, "linkquality": 120}`:

`shared/providers/acme_sensors/v1/events/climate_reported.jadpo`:

```jadpo check project=mqtt-zigbee file=shared/providers/acme_sensors/v1/events/climate_reported.jadpo
/// What a room sensor reports through its bridge.
public type ClimateReported = Event {
    device: Text {
        max_length: 64
    }
    temperature: Temperature {
        wire: Wire.number
        unit: TemperatureUnit.celsius
    }
    humidity: Percentage {
        wire: Wire.percent
    }
    battery: Percentage {
        wire: Wire.percent
    }
}
```

`app.jadpo`:

```jadpo check project=mqtt-zigbee file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        broker: {
            driver: Driver.mqtt
            address: config.broker_address
            private_network: true
            tls: false
            client_id: "house-server"
        }
    }
    events: {
        store: main
    }
    receiving: {
        broker: {
            topics: {
                "zigbee2mqtt/{device}": {
                    events: [AcmeSensors.ClimateReported]
                }
            }
        }
    }
}
```

```jadpo check project=mqtt-zigbee file=config.jadpo hidden
config {
    broker_address: Url
    main_url: PostgresUrl
}
```

```jadpo check project=mqtt-zigbee file=shared/providers/acme_sensors/v1/package.jadpo hidden
/// Acme's sensors, through their bridge.
package AcmeSensors.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=mqtt-zigbee file=shared/providers/acme_sensors/v1/provider.jadpo hidden
/// Acme's bridge.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-sensors.example"
        sandbox: "https://sandbox.acme-sensors.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=mqtt-zigbee file=domains/lighting/entities/lamp.jadpo hidden migrate=initial
entity Lamp {
    id: Uuid
    name: Text {
        max_length: 64
    }

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

When `hall` publishes that, the app gets `ClimateReported` with `device`
`hall`, 21.5 °C, 48% humidity and a battery at 85%. `linkquality` isn't
declared, so it is ignored.

#### When something is wrong

**A message that can't be read** is acknowledged and held for an operator ([How
queues are received](#how-queues-are-received)): one that isn't JSON where an
object is expected, has a type that isn't listed, doesn't fit its event, or is
over 64 KiB. `jadpo deliveries` lists, retries and dismisses them.

**A mistake in a filter** is `receiving.invalid`:

- `#` anywhere but alone at the end, or a wildcard or `{name}` that shares a
  level with other characters;
- a `{name}` or `payload_field:` that isn't a field of every event listed;
- `payload_field:` when a required field comes from neither the message nor the
  topic;
- two filters that could match the same topic, since each message must belong
  to one;
- `$share/`, because one server holds the connection ([One server holds
  it](#one-server-holds-it)).

Here both filters match `tele/hall/STATE`:

```jadpo check project=e-mqtt-overlap file=config.jadpo hidden
config {
    broker_address: Url
    main_url: PostgresUrl
}
```

```jadpo check project=e-mqtt-overlap file=domains/devices/events/plug_reported.jadpo hidden
/// A plug reported its state.
public type PlugReported = Event {
    wire_name: "plug.reported"
    device: Text {
        max_length: 64
    }
    power: Text {
        max_length: 8
    }
}
```

```jadpo check project=e-mqtt-overlap file=app.jadpo expect=receiving.invalid
use devices/events { PlugReported }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        broker: {
            driver: Driver.mqtt
            address: config.broker_address
            private_network: true
            tls: false
            client_id: "house-server"
        }
    }
    events: {
        store: main
    }
    receiving: {
        broker: {
            topics: {
                "tele/{device}/STATE": {
                    events: [PlugReported]
                    payload_field: "power"
                }
                "tele/#": {
                    events: [PlugReported]
                }
            }
        }
    }
}
```

```text output
error: `tele/#` and `tele/{device}/STATE` could both match one topic
 --> app.jadpo:27:17
   |
27 |                 "tele/#": {
   |                 ^^^^^^^^ overlaps another filter
  reason: An MQTT connection's entry in `receiving:` gives `topics:`, mapping each topic filter Jadpo subscribes to onto the events its messages are: `/` between levels, `+` for any one level, `#` alone as the last for any number, and `{name}` for one level put in the field `name` of every event it lists. Each filter gives `events:`, `type_at:` where its messages are of several kinds, `id_at:` for a device that sends an id, `payload_field:` for a bare payload, `qos:`, 0, 1 or 2, and `retained: false` to skip the message a broker keeps on a topic. No two filters may match one topic, so each message belongs to exactly one.
  next: Make the filters match different topics, so each message belongs to one filter and is kept once (agent)
  rule: receiving.invalid
  help: https://jadpo.dev/docs/errors/receiving.invalid

check failed: 1 error, 3 files
```

### Publishing

`topics:` says which events go to each topic. An event goes to one topic, and a
`{name}` level is filled from its field. A value that is empty, or has `/`, `+`
or `#` in it, would go to another topic, so its delivery fails as `refused`.

- **The message** is the event as a JSON object, without the fields that are in
  the topic. With `payload_field:`, it is that one field as a bare value, and
  every other field must be in the topic, so nothing is left out without you
  knowing. On MQTT 5 the message also has the event's id and type, as the user
  properties `id` and `type`.
- **`qos:`** is 1 by default. At 1 or 2, a delivery ends when the broker says
  it has the message. At 0 it ends once the message is written, so one can be
  lost.
- **`retain: true`** has the broker keep the message for clients that connect
  later. Use it for state, never for a command, which a device would carry out
  again each time it reconnects.
- **`expires_after:`** is required, and at most 24 hours
  ([`publishing.invalid`](../errors/publishing.invalid.md)). An event not sent
  in time fails as `expired`. On MQTT 5, the broker also drops a message it
  holds past that time, unless it is retained.
- **While the broker is away,** events wait and are tried again, with the same
  id. On MQTT 5, one the broker won't take from this client is `misconfigured`,
  and one too large is `refused`.
- **Events may arrive out of order,** so put in each one what the device needs
  to tell old from new.

These are `publishing.invalid`:

- a topic with `+` or `#`;
- an event under two topics;
- a `{name}` or `payload_field:` that isn't a field of every event listed;
- with `payload_field:`, a field that is in neither the topic nor the message;
- a topic that one of the connection's own receiving filters matches, since
  your events would come back.

### Publishing in a device's own spelling

Your own events are written in Jadpo's spelling, so `PlugState.off` is sent as
`off`. That suits Shelly's plugs, but Tasmota's want `ON` and `OFF`. For those,
declare the event in a package for the device, with the device's spellings
([Spellings: `wire_name:`](#spellings-wire_name)), and emit that:

`shared/providers/acme_plugs/v1/types/plug_switch.jadpo`:

```jadpo check project=mqtt-tasmota file=shared/providers/acme_plugs/v1/types/plug_switch.jadpo
/// Whether a plug is to be on.
public type PlugSwitch = Enum {
    on: {
        wire_name: "ON"
    }
    off: {
        wire_name: "OFF"
    }
}
```

`shared/providers/acme_plugs/v1/events/plug_switched.jadpo`:

```jadpo check project=mqtt-tasmota file=shared/providers/acme_plugs/v1/events/plug_switched.jadpo
/// A plug told to switch.
public type PlugSwitched = Event {
    wire_name: "plug.switched"
    device: Text {
        max_length: 64
    }
    switch_to: PlugSwitch
}
```

`app.jadpo`:

```jadpo check project=mqtt-tasmota file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        broker: {
            driver: Driver.mqtt
            address: config.broker_address
            private_network: true
            tls: false
            client_id: "house-server"
        }
    }
    events: {
        store: main
    }
    publishing: {
        broker: {
            topics: {
                "cmnd/{device}/POWER": {
                    events: [AcmePlugs.PlugSwitched]
                    payload_field: "switch_to"
                }
            }
            expires_after: 30s
        }
    }
}
```

`domains/lighting/actions/switch_off_hall_lamp.jadpo`:

```jadpo check project=mqtt-tasmota file=domains/lighting/actions/switch_off_hall_lamp.jadpo
use shared/providers/acme_plugs

/// Switches the hall lamp off.
action switch_off_hall_lamp() -> Unit {
    emit AcmePlugs.PlugSwitched {
        device: "hall-lamp"
        switch_to: AcmePlugs.PlugSwitch.off
    }
}
```

```jadpo check project=mqtt-tasmota file=config.jadpo hidden
config {
    broker_address: Url
    main_url: PostgresUrl
}
```

```jadpo check project=mqtt-tasmota file=shared/providers/acme_plugs/v1/package.jadpo hidden
/// Acme's plugs, through their broker.
package AcmePlugs.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=mqtt-tasmota file=shared/providers/acme_plugs/v1/provider.jadpo hidden
/// Acme's plugs.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-plugs.example"
        sandbox: "https://sandbox.acme-plugs.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=mqtt-tasmota file=domains/lighting/entities/lamp.jadpo hidden migrate=initial
entity Lamp {
    id: Uuid
    name: Text {
        max_length: 64
    }

    policy: {
        create: [Access.system]
        read: [Access.system]
    }
}
```

Jadpo publishes `OFF` to `cmnd/hall-lamp/POWER`. The package's event needs a
`wire_name:` of its own, which is also its MQTT 5 `type` (`publishing.invalid`
without one).

Only connections to devices can publish a package's event. Anywhere else, you
publish your app's own ([Publishing events
outward](12-jobs-and-events.md#publishing-events-outward)).

### Where it runs

- **Only natively.** A deployable for Workers is refused
  (`deployable.target_unsupported`, [Targets](#targets)).
- **`jadpo dev` and tests connect to no broker.** `jadpo dev` logs what it
  would publish, and a test catches it. To test what a device sends, emit the
  event in the test.

[How the MQTT driver holds its session](#how-the-mqtt-driver-holds-its-session)
has the detail of repeats, retained messages and reconnecting.

## How the MQTT driver holds its session
<!-- topic: how-the-mqtt-driver-holds-its-session -->

This is the detail behind [The MQTT driver](#the-mqtt-driver).

### Quality of service

MQTT has three levels. A message arrives at the lower of the one its sender
used and the one you ask for.

| `qos:` | Means | Use it for |
|---|---|---|
| 0 | At most once | Readings sent every few seconds, where the next makes up for a lost one |
| 1, the default | At least once. Jadpo acknowledges a message only when its event is saved, and drops repeats, so each event is kept once | Almost everything |
| 2 | Exactly once at the broker, with two more packets for each message | Only where a broker's rules need it |

### Repeats

If Jadpo keeps a message at level 1 or 2 and stops before acknowledging it, the
broker sends it again, marked as a repeat.

- **With `id_at:`,** the device's own id decides. Ids are kept for 30 days.
- **Without it,** Jadpo remembers the number the broker gave each message, and
  a digest of its topic and content. A repeat that matches is dropped. If a
  device publishes the same reading twice, those are two messages, and both are
  kept.

### The session

While Jadpo is away, the broker keeps its subscriptions, and any messages sent
at 1 or 2.

- **For an hour,** on MQTT 5, which is long enough for a deploy. If the
  connection is down for longer, those messages are lost. A broker that keeps
  them for less time says so, and Jadpo logs it.
- **After a new build,** Jadpo subscribes to the filters you added, and
  unsubscribes from those you removed.
- **Messages are kept one at a time, in order.** On MQTT 5, Jadpo asks for at
  most ten at once, so a burst waits at the broker.
- **If the database can't take a message,** Jadpo disconnects without
  acknowledging it, and the broker sends it again later. One at level 0 is
  lost, and counted in the log.
- **Packets over 1 MiB** are never kept, and are logged. On MQTT 5 the broker
  is told not to send them.

### Retained messages

A broker can keep the last message for a topic and send it to each new
subscriber first. Devices often use this for their state, so a new app knows
each device's state at once.

- **They come once for each subscription,** not each time Jadpo reconnects. If
  the broker has forgotten the session, they come again as new events, which is
  how you learn the current state after a long break.
- **`retained: false`** asks for none, for that filter.

### MQTT 5 and 3.1.1

Mosquitto, EMQX, HiveMQ and most others speak both. Jadpo logs which one each
connection uses. On 3.1.1:

- the broker's own settings decide how long it keeps the session;
- a broker may still deliver a message after `expires_after:`, to a device that
  was away;
- a message the broker's rules refuse is dropped, and nobody is told;
- messages have no `id` and `type` properties.

### One server holds it

Of a deployable's servers, one holds the connection, and it both receives and
publishes. If it stops, another takes over within ten seconds.

- **Reconnecting** waits one second, doubling to a minute, with some
  randomness. Each closing and failed try is logged. `/health/ready` lists the
  connection as `connected` or `reconnecting`, and doesn't fail because of it.
- **Jadpo pings** when it has sent nothing for 30 seconds, or the time the
  broker asks for, and reconnects if it hears nothing for 90.
- **A refused username, password or `client_id:`** is logged as
  `misconfigured`, and tried again once a minute. So is a connection that
  another client with the same `client_id:` took over, so the two don't keep
  disconnecting each other.

## Matter devices
<!-- topic: matter-devices -->

Matter is the standard most smart-home devices speak, on Wi-Fi, on Ethernet or
on Thread, a low-power radio network. With a Matter connection your app
controls them itself: lights, plug sockets, sensors, thermostats and radiator
valves. There is no hub or bridge in between. A device already set up in Apple
Home or Google Home can join your app too, and stays in theirs.

Here an app keeps a record of each lamp, switches it, and keeps whether it is
on from what the lamp reports:

`app.jadpo`:

```jadpo check project=matter-connection file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
        }
    }
    events: {
        store: main
    }
    receiving: {
        home: {
            events: [Matter.DeviceAdded, Matter.OnOff.Changed]
        }
    }
}
```

`config.jadpo`:

```jadpo check project=matter-connection file=config.jadpo
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
    main_url: PostgresUrl
}
```

`domains/lighting/entities/lamp.jadpo`:

```jadpo check project=matter-connection file=domains/lighting/entities/lamp.jadpo migrate=initial
/// A lamp, and the part of a Matter device that switches it.
entity Lamp {
    id: Uuid
    endpoint: Matter.Endpoint {
        unique: true
    }
    on: Bool
    /// When the lamp reported that.
    reported_at: Instant

    policy: {
        read: [Access.authenticated, Access.system]
        create: [Access.system]
        update: [Access.authenticated, Access.system]
    }
}
```

`domains/lighting/failures/lamp_offline.jadpo`:

```jadpo check project=matter-connection file=domains/lighting/failures/lamp_offline.jadpo
/// The lamp didn't answer.
type LampOffline = Failure {
    kind: FailureKind.unavailable
    message: "That lamp didn't answer."
}
```

`domains/lighting/actions/switch_lamp.jadpo`:

```jadpo check project=matter-connection file=domains/lighting/actions/switch_lamp.jadpo
use app { home }
use lighting/entities { Lamp, LampNotFound }
use lighting/failures { LampOffline }

/// Switches a lamp on or off. The lamp's report says when it has.
action switch_lamp(lamp_id: Lamp.id, on: Lamp.on) fails LampNotFound, LampOffline -> Unit {
    var lamp: Lamp = attempt Lamp.get(lamp_id)
    if (on) {
        attempt home.on_off.on(lamp.endpoint) {
            unreachable: LampOffline
        }
    } else {
        attempt home.on_off.off(lamp.endpoint) {
            unreachable: LampOffline
        }
    }
}
```

`domains/lighting/subscribers/keep_lamp_state.jadpo`:

```jadpo check project=matter-connection file=domains/lighting/subscribers/keep_lamp_state.jadpo
use lighting/actions { note_lamp_state }

/// Keeps each lamp's `on` as the lamp reports it.
subscriber keep_lamp_state {
    on: Matter.OnOff.Changed
    run: note_lamp_state(event)
}
```

`domains/lighting/actions/note_lamp_state.jadpo`:

```jadpo check project=matter-connection file=domains/lighting/actions/note_lamp_state.jadpo
use lighting/entities { Lamp }
use lighting/failures { LampNotKeptYet }
use lighting/queries { lamp_by_endpoint }

/// Keeps what a lamp reported, unless a later report came first.
action note_lamp_state(report: Matter.OnOff.Changed) fails LampNotKeptYet -> Unit {
    var reported_at: Instant = report.received_at
    match lamp_by_endpoint(report.endpoint) {
        some(lamp) -> {
            if (reported_at >= lamp.reported_at) {
                Lamp.update(lamp) {
                    set: {
                        on: report.state.on_off
                        reported_at: reported_at
                    }
                }
            }
        }
        none -> reject LampNotKeptYet
    }
}
```

```jadpo check project=matter-connection file=domains/lighting/queries/lamp_by_endpoint.jadpo hidden
use lighting/entities { Lamp }

/// The lamp a device's endpoint switches, if there is one.
query lamp_by_endpoint(endpoint: Matter.Endpoint) -> Lamp? {
    from: Lamp
    where: Lamp.endpoint == endpoint
}
```

```jadpo check project=matter-connection file=domains/lighting/actions/add_lamps.jadpo hidden
use lighting/entities { Lamp }
use lighting/failures { LampTaken }

/// Adds a lamp for each part of a new device that switches on and off.
action add_lamps(device: Matter.Device) fails LampTaken -> Unit {
    for part in device.endpoints {
        if (list.contains(part.clusters, Matter.Cluster.on_off)) {
            attempt Lamp.create {
                set: {
                    endpoint: part.endpoint
                    on: false
                    reported_at: device.paired_at
                }
                conflict: {
                    Lamp.endpoint: LampTaken
                }
            }
        }
    }
}
```

```jadpo check project=matter-connection file=domains/lighting/subscribers/keep_new_lamps.jadpo hidden
use lighting/actions { add_lamps }

/// Adds the lamps of each device that joins.
subscriber keep_new_lamps {
    on: Matter.DeviceAdded
    run: add_lamps(event.device)
}
```

```jadpo check project=matter-connection file=domains/lighting/failures/lamp_not_kept_yet.jadpo hidden
/// A lamp reported before its record was made, so its report is taken again.
type LampNotKeptYet = Failure {
    kind: FailureKind.unavailable
    message: "That lamp isn't kept yet."
}
```

```jadpo check project=matter-connection file=domains/lighting/failures/lamp_taken.jadpo hidden
/// The device's lamp is kept already.
type LampTaken = Failure {
    kind: FailureKind.conflict
    message: "That device has a lamp already."
}
```

| Line | What it does |
|---|---|
| `driver: Driver.matter` | The connection to your devices. `home` is your name for it |
| `fabric: config.home_fabric` | The setting with the keys that devices trust |
| `events: [Matter.DeviceAdded, Matter.OnOff.Changed]` | What the app hears: new devices, and anything switched on or off |
| `endpoint: Matter.Endpoint {` | The part of a device that this lamp is |
| `attempt home.on_off.on(lamp.endpoint) {` | Sends the command to it |
| `unreachable: LampOffline` | Fails with your own failure if it doesn't answer |
| `on: Matter.OnOff.Changed` | Runs each time a device reports a change |
| `if (reported_at >= lamp.reported_at) {` | Ignores a report older than the one kept, since events may arrive out of order |

Not shown are the other failures, the query `lamp_by_endpoint`, and the
subscriber to `Matter.DeviceAdded` that makes a `Lamp` for each new device that
can be switched.

| To | Read |
|---|---|
| Add and remove devices | [Pairing Matter devices](#pairing-matter-devices) |
| Command them and hear their reports | [Controlling Matter devices](#controlling-matter-devices) |
| See which devices Jadpo knows, and their values | [Matter types](19-standard-library.md#matter-types) |
| Reach devices on Thread | [Thread networks](#thread-networks) |
| Know the detail | [How the Matter controller works](#how-the-matter-controller-works) |

### The connection

A **fabric** is a set of devices and the keys they trust. Your app has one,
through one connection (`connection.matter_repeated`). A device can be on
several fabrics, such as yours and Apple Home's.

| Key | What it is |
|---|---|
| `fabric:` | A `Matter.Fabric` setting with the fabric's keys ([Making a fabric](#making-a-fabric)). It is always secret, and your code can't read it |
| `domains:` | The domains whose actions may call it (`connection.domain_not_listed`) |
| `label:` | The name other apps show for yours, such as under "Connected services" in Apple Home: at most 32 characters. Your application's name by default |
| `interface:` | The network interface to find devices on, such as `eth0`. By default, all but loopback and those made by containers, a VPN or Jadpo. Jadpo then reaches devices only through the one you name, when pairing and afterwards |
| `test_devices: true` | Lets devices with test certificates pair ([Test devices](#test-devices)) |
| `timeout:`, `rate_limit:`, `audit:` | How commands are sent and kept ([Commands, reads and writes](#commands-reads-and-writes)) |
| `wifi:`, `thread:` | What a new device needs to join your network ([Pairing a new device](#pairing-a-new-device)), or a Thread radio of Jadpo's own ([Thread networks](#thread-networks)) |

Mistakes are `connection.key_missing`, `connection.key_invalid` and
`connection.value_invalid`. [The network report](#the-network-report) says the
connection reaches `the local network`, and `network.jadpo_record` keeps it as
`host the local network`. So a new one needs a person to accept
`NetworkChange.host_added`.

With `interface:`, Jadpo reaches a device in one of two ways: at an address on
that interface's own networks, or at an IPv6 address that the machine's route
leads to through that interface. A Thread device behind a border router has an
address of the second kind.

### Making a fabric

`jadpo matter fabric new` makes the keys, on your machine. Run it once for each
place the app runs, such as development and production:

```text
$ jadpo matter fabric new home_fabric --root-key ~/keys/home-fabric-root.pem
  fabric    5A3C9E01D2F4B687
  vendor    0xFFF1, a test vendor ID
  setting   HOME_FABRIC in .env.local
  root key  ~/keys/home-fabric-root.pem, readable by you only

✓ made  fabric home_fabric

→ jadpo matter pair  pairs its first device
```

- **The setting** has what the running app needs. It is written to
  `.env.local`, and never shown. `--stdout` sends it to a pipe instead, for a
  secret manager. If the setting already has a value, the command refuses
  (`cli.config_generate_refused`), because replacing it would cut you off from
  every paired device.
- **The root key** goes to the file `--root-key` names, readable only by you.
  The app never has it. Keep it offline: you need it only to make [a new
  intermediate key](#a-new-intermediate-key).
- **The vendor ID** is `0xFFF1`, which is kept for testing, so other apps may
  say your app's maker is unknown. If your company has one of its own, give it
  with `--vendor-id`.

**Back up both the setting and the database.** Jadpo keeps the devices it knows
in the database that `events: { store: }` names.

- If you lose the setting, you must pair every device again.
- If you lose the database, or restore an old copy, some devices will trust
  your fabric while Jadpo doesn't know them. Reset each, or remove it in
  another app, and pair it again.

### Devices and endpoints

Jadpo keeps a `Matter.Device` for each device on the fabric:

| Field | Type | Holds |
|---|---|---|
| `id` | `Matter.DeviceId` | Jadpo's id for the device, a `Uuid`, never reused |
| `node_id` | `Matter.NodeId` | Its 64-bit node id on the fabric, shown in hex |
| `label` | `Matter.DeviceLabel?` | The name the device was paired with, at most 32 characters |
| `vendor_id`, `vendor_name` | `Matter.VendorId`, `Text?` | Its maker, as the device says |
| `product_id`, `product_name` | `Matter.ProductId`, `Text?` | Its product |
| `serial_number`, `unique_id` | `Text?` | As the device gives them, when it does |
| `software_version` | `Text?` | The version its software reports |
| `endpoints` | `List<Matter.DeviceEndpoint>` | Its parts, below |
| `network` | `Matter.Network` | `ethernet`, `wifi` or `thread` |
| `attestation` | `Matter.Attestation` | `production`, or `test` for a [test device](#test-devices) |
| `paired_at` | `Instant` | When it joined the fabric |

An **endpoint** is one part of a device. A power strip has one for each socket,
and a lamp with a sensor has one for the light and one for the sensor. Each
`Matter.DeviceEndpoint` has:

- `endpoint`, its `Matter.Endpoint`;
- `device_types`, such as `Matter.DeviceType.dimmable_light`;
- `clusters`, the groups of things it can do, such as `Matter.Cluster.on_off`;
- `features`, the optional features of those, such as
  `Matter.Thermostat.Feature.heating`.

**A `Matter.Endpoint` is the address you send a command to.** Keep it in a
field of your record, as `Lamp` does; it is stored in two columns. Only Jadpo
makes one, in a `Matter.Device` or an event. Your code can't build one, and it
can't come from a request, `json.read`, a token, a model's answer, a queue, a
setting or a package (`type.matter_endpoint_made`). So nobody outside can point
a command at a device your records don't have.

**To read the fabric's devices,** use `home.devices.get(device_id)`, which
fails with `device_gone` if it has left, or `home.devices.list()`, a
`Page<Matter.Device>` with the newest first. Neither uses the network. A
`Matter.DeviceId` can come from a request, so a person can pick a device.

### Keys and secrets

- **The fabric's keys** are in its setting, which only the connection can read
  ([Secrets](10-configuration-and-time.md#secrets)). The database has no
  private key.
- **The root key** stays off the server.
- **Pairing codes, and Wi-Fi and Thread passwords,** are never stored, logged,
  shown or put in an event. `jadpo dev`'s logs say `<redacted>`.
- **Who may command a device** is policy, and every command is logged
  ([Commands, reads and writes](#commands-reads-and-writes)).

### Where it runs

- **Only natively.** A deployable for Workers is refused
  (`deployable.target_unsupported`, [Targets](#targets)).
- **On the devices' own network.** Jadpo finds devices with mDNS and reaches
  them over IPv6. A container needs the host's network, such as `network_mode:
  host`.
- **On Linux or macOS.** Bluetooth needs BlueZ on Linux, and Apple's developer
  profile on a Mac ([Pairing a new device](#pairing-a-new-device)).
- **In one deployable, on one server.** Put the routes that command devices and
  the subscribers that hear them in the same deployable
  (`deployable.matter_shared`). A second server waits as a standby: it isn't
  ready, serves nothing, and takes over within ten seconds of the first
  stopping. A server that can't confirm it still holds the fabric stops sending
  commands.
- **If the controller can't start,** as when `interface:` names one the machine
  doesn't have, the log says why, and Jadpo keeps trying. Until then, calls
  fail with `unreachable`.

**`/health/ready`** lists the connection, as `{"fabric": "held", "reachable":
2, "devices": 3}`. It doesn't fail because a device or the radio is off.

| Key | Values |
|---|---|
| `fabric` | `held` by this server; `standby`, waiting, and not ready; or `no_fabric`, in `jadpo dev` before you make one |
| `reachable`, `devices` | How many devices answer, of how many |
| `controller` | `stopped` or `failing`, only when something is wrong |
| `radio` | For a [Thread radio of its own](#through-a-radio-of-jadpos-own): `opening`, `refused`, `joining`, `joined`, `lost` or `stopped` |

### Matter in development and tests

**In `jadpo dev`** the connection is real, with a fabric of its own in
`.env.local`. A device paired there is paired again for production. Without a
fabric the app still starts, with no devices.

You can work with no hardware. `jadpo matter simulate on_off_plug_in_unit` adds
a simulated device, of any type Jadpo knows, to a fabric you have made. It has
no certificate. It reports its state as it joins, and after each command or
write. `on`, `off`, `toggle`, `move_to_level` and `set_active_preset_request`
change what they would on a real device, and any other command just succeeds.
It starts afresh when the app restarts.

**In tests** the fabric is simulated and starts empty. `make.Matter.Device`
adds a device. Here is a lamp switched by the plug it is in, and its test:

```jadpo check project=matter-lamps file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
        }
    }
    events: {
        store: main
    }
}
```

```jadpo check project=matter-lamps file=config.jadpo
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

```jadpo check project=matter-lamps file=domains/lighting/entities/lamp.jadpo migrate=initial
/// A lamp, and the part of a Matter device that switches it.
entity Lamp {
    id: Uuid
    endpoint: Matter.Endpoint {
        unique: true
    }

    policy: {
        read: [Access.authenticated]
        update: [Access.authenticated]
    }
}
```

```jadpo check project=matter-lamps file=domains/lighting/failures/lamp_offline.jadpo
/// The lamp's plug didn't answer.
type LampOffline = Failure {
    kind: FailureKind.unavailable
    message: "That lamp didn't answer."
}
```

```jadpo check project=matter-lamps file=domains/lighting/actions/switch_on.jadpo
use app { home }
use lighting/entities { Lamp, LampNotFound }
use lighting/failures { LampOffline }

/// Switches a lamp on.
action switch_on(lamp_id: Lamp.id) fails LampNotFound, LampOffline -> Unit {
    var lamp: Lamp = attempt Lamp.get(lamp_id)
    attempt home.on_off.on(lamp.endpoint) {
        unreachable: LampOffline
    }
}
```

```jadpo check project=matter-lamps file=domains/lighting/actions/switch_on.test.jadpo
use app { home }
use lighting/entities { Lamp }
use lighting/failures { LampOffline }

test "a lamp switches on through its plug" {
    var plug: Matter.Device = make.Matter.Device {
        device_types: [Matter.DeviceType.on_off_plug_in_unit]
        label: "Desk lamp"
    }
    match list.first(plug.endpoints) {
        some(part) -> {
            var lamp: Lamp = make.Lamp {
                endpoint: part.endpoint
            }
            attempt switch_on(lamp.id)
            assert home.on_off.on.requests == [
                Matter.OnOff.On {
                    endpoint: part.endpoint
                }
            ]
        }
        none -> {
            assert list.count(plug.endpoints) == 1
        }
    }
}

test "a lamp whose plug doesn't answer is offline" {
    fakes: {
        home.on_off.on: [unreachable]
    }
    var plug: Matter.Device = make.Matter.Device {
        device_types: [Matter.DeviceType.on_off_plug_in_unit]
    }
    match list.first(plug.endpoints) {
        some(part) -> {
            var lamp: Lamp = make.Lamp {
                endpoint: part.endpoint
            }
            assert switch_on(lamp.id) fails LampOffline
        }
        none -> {
            assert list.count(plug.endpoints) == 1
        }
    }
}
```

| Line | What it does |
|---|---|
| `make.Matter.Device {` | Pairs a simulated device, with an endpoint for each type in `device_types:` |
| `home.on_off.on.requests == [` | What the code sent, each with its endpoint and fields |
| `home.on_off.on: [unreachable]` | Makes the next command fail |

- **Optional parts.** `clusters:` and `features:` add them. A radiator valve is
  a `thermostat` and a `power_source`, with `Matter.Thermostat.Feature.heating`
  and `Matter.PowerSource.Feature.battery`. Endpoints are numbered from 1.
  `clusters:` join the first, and a feature joins every endpoint with its
  cluster, or the first if none has it.
- **What calls answer.** A command succeeds, and a read gives the state a new
  device of that type starts with.
- **What `fakes:` can script.** `unreachable`, `unsupported`, `refused`,
  `device_gone`, `lost` for an answer that never came and, for a read, a
  `Matter.<Cluster>.State` ([Fakes for
  integrations](13-testing.md#fakes-for-integrations)).
- **`.requests`** is a list of the command's type, such as
  `Matter.OnOff.Toggle`. Reads and writes have none.
- **A simulated device in a test reports nothing by itself.** Call the
  subscriber's action with the event it would send, as here for the lamp at the
  top of this topic:

`domains/lighting/actions/note_lamp_state.test.jadpo`:

```jadpo check project=matter-connection file=domains/lighting/actions/note_lamp_state.test.jadpo
use lighting/actions { add_lamps }
use lighting/queries { lamp_by_endpoint }

test "a lamp's record follows what its device reports" {
    var plug: Matter.Device = make.Matter.Device {
        device_types: [Matter.DeviceType.on_off_plug_in_unit]
    }
    attempt add_lamps(plug)
    match list.first(plug.endpoints) {
        some(part) -> {
            attempt note_lamp_state(
                Matter.OnOff.Changed {
                    endpoint: part.endpoint
                    state: make.Matter.OnOff.State {
                        on_off: true
                    }
                    changed: [Matter.OnOff.Attribute.on_off]
                    received_at: clock.now
                }
            )
            match lamp_by_endpoint(part.endpoint) {
                some(lamp) -> {
                    assert lamp.on
                }
                none -> {
                    assert list.count(plug.endpoints) == 0
                }
            }
        }
        none -> {
            assert list.count(plug.endpoints) == 1
        }
    }
}
```

## Pairing Matter devices
<!-- topic: pairing-matter-devices -->

A device joins your app's fabric by pairing, from a code, and leaves it by
removal. Jadpo checks each device's certificates before it joins
([Attestation](#attestation)).

### Pairing a device

Usually the device is already set up in another app:

1. In Apple Home, Google Home or the maker's app, turn on the device's pairing
   mode. It shows a code.
2. Give Jadpo that code while it lasts, which is usually 15 minutes.

A device on Ethernet, or already on your Wi-Fi some other way, pairs from the
code on its label. For one straight out of its box, see [Pairing a new
device](#pairing-a-new-device).

From the command line, `jadpo matter pair` asks for the code, and hides it as
you type:

```text
$ jadpo matter pair --label "Desk lamp"
jadpo matter pair · home · fabric 5A3C9E01D2F4B687
✓ Pairing code  hidden
✓ Found the device on the network, discriminator 15 (short)
✓ Verified its attestation
✓ Issued its certificate, node 0x0000000000000007
✓ Read its 2 endpoints, dimmable_light and temperature_sensor

✓ paired  Desk lamp · 4c1e77a0 · Example Lighting A19 in 18.4 s
→ jadpo matter devices show 4c1e77a0  shows its endpoints and clusters
```

In your app, an action pairs, so a person can add a device from your own frontend:

```jadpo fragment
// domains/lighting/actions/add_device.jadpo
use app { home }

/// Starts pairing the device whose code a person typed.
action add_device(pairing: DevicePairing) -> Matter.PairingId {
    return home.devices.pair(pairing.code, label: pairing.label)
}
```

- **The code** is a `Matter.SetupCode`: the 11 or 21 digits shown, or the text
  of the QR code, which starts `MT:`. It is a [secret
  value](19-standard-library.md#secret-values), so it is never stored, logged,
  put in an event or sent to a provider
  ([`type.setup_code_sent_to_provider`](../errors/type.setup_code_sent_to_provider.md)).
- **Who may pair** needs a line under `actions:`, for this action or one that
  calls it, because the fabric's devices aren't your records ([The fabric's
  devices](09-policy.md#the-fabrics-devices)).
- **It takes up to a minute,** so the call returns a `Matter.PairingId` at
  once, and pairing goes on in the background. Then you get
  `Matter.DeviceAdded` or `Matter.PairingFailed`, with that id. If you need to
  finish something afterwards, save the id in a record, and find it from your
  subscriber.
- **One pairing runs at a time,** and up to 32 wait. Any more fail as
  `interrupted`, and so does one that was running or waiting when the server
  stopped, because the code was never kept.
- **A pairing that fails** normally leaves the device as it was.

`Matter.PairingFailed`'s `reason` is a `Matter.PairingRefusal`:

| Reason | Means |
|---|---|
| `not_found` | No device with the code's discriminator answered, on the network or, where it is searched, over Bluetooth |
| `wrong_code` | A device answered, and the passcode didn't open a session |
| `attestation` | It failed a check of [Attestation](#attestation): its certificates didn't verify against an authority Jadpo trusts, or its signature or its product's certification didn't |
| `test_device` | Its certificates are a test authority's, and the connection doesn't allow test devices |
| `revoked` | Its certificate is on the CSA's list of revoked ones |
| `no_network` | It needs Wi-Fi or Thread credentials the connection doesn't have |
| `refused` | The device refused a step, as its status said, or asked for one Matter doesn't allow. Or it was still busy pairing with someone else after a minute or more |
| `timed_out` | It stopped answering |
| `interrupted` | The server stopped while pairing, or lost the fabric or its store, or too many pairings were waiting |

The log and `jadpo matter pair` say more, such as which check failed. [How the
Matter controller works](#how-the-matter-controller-works) has each step.

### Pairing a new device

A device out of its box isn't on any network yet. As a phone does, Jadpo
reaches it over Bluetooth and gives it your network's password. Say which
network in the connection:

```jadpo check project=matter-wifi file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
            wifi: {
                ssid: config.home_wifi_name
                password: config.home_wifi_password
            }
            thread: {
                dataset: config.home_thread_dataset
            }
        }
    }
    events: {
        store: main
    }
}
```

```jadpo check project=matter-wifi file=config.jadpo
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
    /// The credentials of the Thread network new devices join.
    home_thread_dataset: Matter.ThreadDataset
    /// The name of the Wi-Fi network new devices join.
    home_wifi_name: Text
    /// Its password.
    home_wifi_password: Text {
        secret: true
    }
}
```

```jadpo check project=matter-wifi file=domains/lighting/entities/lamp.jadpo hidden migrate=initial
/// A lamp, and the part of a Matter device that switches it.
entity Lamp {
    id: Uuid
    endpoint: Matter.Endpoint {
        unique: true
    }

    policy: {
        read: [Access.authenticated]
        update: [Access.authenticated]
    }
}
```

- **`wifi:`** has the network's name, `ssid:`, and its `password:`, a `secret:
  true` setting. Both are required. You can make the name secret too.
- **`thread:`** has a `dataset:`, a `Matter.ThreadDataset` setting with the
  Thread network's credentials ([Thread networks](#thread-networks)). It is
  always secret.

Give either or both, and each device gets the one it needs. They must come from
settings (`connection.key_missing`, `connection.value_invalid`). If a setting
can't be right, such as a password that isn't 8 to 64 long, the app stops as it
starts, and names the setting but not its value.

A device that needs a network you haven't given fails with `no_network`, before
it is given a certificate. `jadpo matter pair` names joining that network as the
step that failed. A device on Ethernet needs no credentials.

`jadpo matter pair` says how it found the device:

```text
$ jadpo matter pair --label "Desk lamp"
jadpo matter pair · home · fabric 5A3C9E01D2F4B687
✓ Pairing code  hidden
✓ Found the device over Bluetooth, discriminator 15 (short)
✓ Verified its attestation
✓ Issued its certificate, node 0x0000000000000007
✓ Gave it the Wi-Fi network
✓ Read its 1 endpoint, dimmable_light

✓ paired  Desk lamp · 4c1e77a0 · Example Lighting A19 in 31.2 s
→ jadpo matter devices show 4c1e77a0  shows its endpoints and clusters
```

A Thread device that joined, but that this machine has no route to, fails with
`timed_out`, and says what the machine needs ([Through a border router on your
network](#through-a-border-router-on-your-network)).

#### Bluetooth

The machine that runs the app needs Bluetooth, within a few metres of the device.

- **On Linux** it uses BlueZ. On some systems the app's user must be in the
  `bluetooth` group, and a container needs the host's
  `/run/dbus/system_bus_socket`. With `wifi:` or `thread:`, Jadpo turns on an
  adapter that is off.
- **On a Mac** you need Apple's "Bluetooth Central Matter Client Developer
  Mode" profile, which Apple offers to developers and which expires. Also allow
  Bluetooth for the terminal, in System Settings under Privacy & Security.
  Without the profile, add the device to Apple Home and share it from there.

If Bluetooth can't be used, Jadpo still searches the network. If it finds
nothing, the log and `jadpo matter pair` say why.

### Removing a device

Run `jadpo matter remove <device>`, or call `home.devices.remove(device_id)` in
an action. Jadpo:

1. tells the device to forget your fabric. Other apps that control it keep it;
2. deletes its record, and emits `Matter.DeviceRemoved` with the reason
   `Matter.RemovalReason.removed`, so you can tidy up the records that had its
   endpoints.

Any later call to it fails with `device_gone`.

**If the device can't be reached,** removal is refused
(`matter.remove_unreachable`, or `unreachable` from the call), because the
device would still trust your fabric. To remove it anyway, use `--forget`, or
`forget: true`. It keeps trusting your fabric until someone resets it.

**If the server stops half-way,** Jadpo finishes the job within a few minutes,
or puts the device back on the list for you to remove again.

A device's number is never used again, so a record with an old endpoint can't
reach a new device.

#### When a device leaves by itself

Someone may reset a device, or remove your app from it in another app. If the
device tells Jadpo so over a secure session, Jadpo deletes its record and emits
`Matter.DeviceRemoved` with `Matter.RemovalReason.left`.

If it was reset while the server was stopped, it can only say so without proof,
and anything on the network could say the same. So Jadpo treats it as
`unreachable`, and `jadpo matter devices` shows what it says. Remove it with
`--forget`.

### Attestation

Before a device joins, Jadpo checks that it is genuine, so one that only claims
to be a certified lock never gets onto your fabric. It checks that:

- the device's certificate leads back to an authority listed by the CSA, which
  runs the Matter standard, and the vendor and product in each certificate
  agree;
- none of the certificates has been withdrawn;
- the certificate really is the device's, by asking it to sign something new;
- the CSA has certified the product. A provisional certification counts.

The lists come with each Jadpo release ([The trust store](#the-trust-store)). A
device that fails any check is refused, and no setting turns a check off.

#### When a revocation list is missing

Makers publish lists of the certificates they have withdrawn, or **revoked**.
Sometimes one of these lists can't be read when a Jadpo release is made. A
device that the missing list might name still pairs, if it passes every check.
The log then warns once, as `matter.revocation_unknown`, with the device, each
missing list and why it wasn't read. A device named on a list Jadpo does have
is always refused.

#### A device revoked after it pairs

A certificate can be revoked after its device has paired. So each time a server
takes the fabric, it first checks every paired device against the lists in its
own release. It does this before it sends a command or listens to a device.

A device that a list names is revoked for every server, and for good:

- The log says so once, as `matter.device_revoked`, and `jadpo matter devices`
  shows it.
- Commands, writes and reads fail as `refused`, including deliveries already
  waiting. The device can't be shared.
- Nothing it reports is kept or becomes an event.
- It stays on the fabric until you remove it, with `jadpo matter remove` or
  `home.devices.remove`.

A running app doesn't download lists. It learns of a new revocation when you
deploy a newer release of Jadpo. While the lists can't be read, no server takes
the fabric.

A device paired by an older Jadpo may have no record of what a list would name
it by. It isn't refused, and `jadpo matter devices show` says its revocation is
unknown.

A Thread network is yours, not the app's. So a [border
router](#jadpo-as-a-border-router) still publishes a revoked device and passes
on its traffic.

#### Test devices

Devices you build yourself from Matter's open-source code have test
certificates, which anyone can make. Jadpo refuses them unless the connection
says `test_devices: true`. They are still checked, against the test
authorities, and their `attestation` is `Matter.Attestation.test`.

Because this lets in devices nobody certified, turning it on needs a person to
accept it ([acceptance](18-records-and-manifest.md#acceptances)): `home:
PolicyChange.matter_test_devices`.

### Sharing a device, and its access

To let another app control a device too, run `jadpo matter share <device>`, and
give the other app the code:

```text
$ jadpo matter share 4c1e77a0
  code     1398-710-2657
  qr code  MT:-24J0C0R15MZ5T5I300
  window   15 minutes, or until an app pairs with the code

✓ shared  Desk lamp · 4c1e77a0

→ jadpo matter share 4c1e77a0  makes a new code if this one is lost
```

- **The code is new each time,** and works for one pairing. It is shown once,
  and Jadpo doesn't keep it.
- **Sharing again** replaces the code, and stops a pairing that is using the
  old one.
- **If another app, or the device's own button, has already opened it for
  pairing,** Jadpo leaves that alone and shows no code.
- **If the device doesn't answer,** is being changed by another app or refuses,
  it isn't shared (`matter.unavailable`). Try again.

Sharing never changes what another app may do, and neither does pairing a
device another app shares. Removing the device from one app leaves it in the
other.

#### A new intermediate key

The keys in your setting are signed by the root key. To replace them, run
`jadpo matter fabric rotate home_fabric --root-key <file>`, then restart the
app.

Paired devices keep working, on the old setting and the new, because they trust
the root key, which doesn't change. So you can update servers one at a time, or
go back. If the command fails, the old setting still works.

**This doesn't help if the setting has leaked.** Matter has no way to tell a
device that a key is no longer good, so whoever has the old setting can still
command every device on the fabric. In that case, make a new fabric:

1. Remove each device with `jadpo matter remove`.
2. Delete the setting's line.
3. Run `jadpo matter fabric new`.
4. Pair the devices again.

## Controlling Matter devices
<!-- topic: controlling-matter-devices -->

Your actions send commands to a device, read it and change its settings. What
the device reports arrives as events.

### Commands, reads and writes

What a device can do is grouped in clusters, such as switching on and off. Each
cluster is a group of calls on the connection: `home.on_off`,
`home.level_control`, `home.thermostat`. The endpoint always comes first:

| Call | Does | Example |
|---|---|---|
| `<cluster>.<command>(endpoint, ...)` | Sends one of the cluster's commands, its fields as named arguments | `home.level_control.move_to_level(lamp.endpoint, level: 128, transition_time: 1s)` |
| `<cluster>.write_<attribute>(endpoint, value)` | Sets one attribute the cluster lets you write | `home.thermostat.write_occupied_heating_setpoint(room.endpoint, 21degC)` |
| `<cluster>.read(endpoint)` | Reads the cluster's attributes from the device now | `home.thermostat.read(room.endpoint)`, a `Matter.Thermostat.State` |

Values are Jadpo's own types: a setpoint is a `Temperature`, a transition a
`Duration`, a mode an enum ([Matter
types](19-standard-library.md#matter-types)). You can leave out a field that is
optional in Matter, such as `transition_time:`.

Only actions can call the connection, and never in a loop
(`effect.call_in_loop`). To switch off every lamp, emit an event for each, and
have a subscriber switch each one.

A call can fail in these ways, which you map as you do a provider's
([Failures](#failures)):

| Code | Kind | Means |
|---|---|---|
| `unreachable` | `unavailable` | No session could be opened, or the device didn't answer, and the command surely did nothing or is safe to send again |
| `unsupported` | `rejected` | The endpoint has no such cluster, command, attribute or feature. Jadpo checks its record of the device first, and sends nothing |
| `refused` | `rejected` | The device refused it; its `internal` field `status`, a `Matter.Status`, says why, such as `constraint_error` for a setpoint past its limits. Also a read the device answered with a value Matter doesn't allow, and any call to a [revoked](#a-device-revoked-after-it-pairs) device, which is sent nothing |
| `device_gone` | `not_found` | The device is no longer on the fabric |

`rate_limited`, `timed_out` and `outcome_unknown` can happen too, as on any
outside call.

#### Commands that are safe to send again

| Command | If its answer is lost |
|---|---|
| Sets a value: `on`, `off`, `move_to_level`, any write | It is `unreachable`, and can be sent again, since doing it twice does no harm. An action can have several ([Several changing calls in one action](12-jobs-and-events.md#several-changing-calls-in-one-action)) |
| Changes a value by a step: `toggle`, `step`, `setpoint_raise_lower` | It is `outcome_unknown`, and isn't sent again, since that could toggle twice. In a subscriber, it is held for an operator ([Parked, never sent again blindly](16-built-in-services.md#parked-never-sent-again-blindly)). It must be the only changing call in its action (`step.unkeyed`) |
| Reads | It is read again |

So prefer `on` and `off` to `toggle`.

#### How long a call waits, and how often

- **`timeout:`** is 5 seconds by default, and at most 30. It includes waiting
  behind earlier calls to the same device. A call that isn't sent in time fails
  with `unreachable`, and so does one made while 32 are waiting. A battery
  device may answer only when it wakes, so reading one can take the whole time.
- **`rate_limit:`** is how many commands and writes each device can be sent:
  `rate_limit: { commands: 10 within: 1s }` by default. One over the limit
  fails with `rate_limited`. This protects the device, and the Thread network
  it shares, from code such as a slider that sends every step.

#### Every command is kept

Jadpo logs every command and write, as an [audit
trail](16-built-in-services.md#audit-trail) does for changes to a record. Reads
aren't logged. Each entry has:

- when it was sent, and by whom: the caller, or `system` for a subscriber or
  schedule;
- the action, the request and its trace;
- the device, the endpoint, the command and its fields;
- how it ended: `done`, the device's own status, `unreachable`, `rate_limited`
  or `outcome_unknown`.

The entry is written before the command is sent, so one that was out when the
server stopped is still there. It becomes `outcome_unknown` within two minutes.

| To | Use |
|---|---|
| Read the log | `jadpo matter log`, with `--device` for one device |
| Hear each entry as an event | A subscriber to `Matter.CommandRecorded`, or list it in `publishing:` |
| Change how long entries are kept, a year by default | `audit: { retention: { after: config.matter_log_retention } }`, a `Duration` setting |

When a person is erased, their id in these entries becomes `<erased>` ([Erasure
and the records it
keeps](16-built-in-services.md#erasure-and-the-records-it-keeps)).

#### Who may send a command

Commanding a device through one of your records counts as updating that record:
switching a lamp changes the lamp. So the caller needs the record's `update`,
or the action needs a line under `actions:` that says who may run it ([Commands
to a Matter device](09-policy.md#commands-to-a-matter-device)).

- **The record the endpoint came from decides.** If you copy an endpoint to
  another record, whoever may update that one can command the device.
- **An endpoint that came from no record** has nothing to decide by, such as
  one from `home.devices`, an event, a parameter or a list. The action that
  sends the command then needs its own line under `actions:`.
- **Subscribers, schedules and later runs** act as the system, so name
  `Access.system`.
- **The check comes first,** so a caller who is refused learns nothing about
  the device.

### What devices report

List the events you want under `receiving:`. For each cluster's event, Jadpo
asks every device that has the cluster to report it:

`app.jadpo`:

```jadpo check project=matter-readings file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
        }
    }
    events: {
        store: main
    }
    receiving: {
        home: {
            events: [
                Matter.TemperatureMeasurement.Changed,
                Matter.OccupancySensing.Changed,
                Matter.PositionsChanged,
                Matter.ElectricalPowerMeasurement.Changed
            ]
            min_interval: 10s
            max_interval: 5m
        }
    }
}
```

```jadpo check project=matter-readings file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
}
```

Each `Matter.<Cluster>.Changed` event has:

| Field | Type | Holds |
|---|---|---|
| `endpoint` | `Matter.Endpoint` | The endpoint that reported |
| `state` | `Matter.<Cluster>.State` | Every attribute of the cluster, as it now is |
| `changed` | `Set<Matter.<Cluster>.Attribute>` | Which of them this report changed |
| `received_at` | `Instant` | When Jadpo had the report |

- **You get an event only when something changed.** The first report from a new
  device counts as a change, with every attribute in `changed`.
- **`min_interval:` and `max_interval:`** ask a device to report no more often
  than the first, and at least as often as the second, even if only to say it
  is there. They are 1 second and 1 minute by default, and at most an hour
  ([`receiving.invalid`](../errors/receiving.invalid.md)). If a device reports
  too often, its reports are combined into one event. A battery sensor may
  choose a longer maximum, and Jadpo accepts that, up to an hour.
- **Events may arrive out of order.** Ignore one whose `received_at` is older
  than what you have.
- **A value Matter doesn't allow** is left out and logged, and the attribute
  stays as it was.

These events are about the devices themselves:

| Event | Fields | When |
|---|---|---|
| `Matter.DeviceAdded` | `device: Matter.Device`, `pairing: Matter.PairingId?` | A device joined the fabric; `pairing` is the id your action's pairing gave, and `none` for one `jadpo matter pair` paired |
| `Matter.PairingFailed` | `pairing: Matter.PairingId`, `reason: Matter.PairingRefusal` | A pairing your action started didn't finish |
| `Matter.DeviceChanged` | `device: Matter.Device` | A device's endpoints, names or software changed, as after an update |
| `Matter.DeviceRemoved` | `device_id: Matter.DeviceId`, `reason: Matter.RemovalReason` | A device left the fabric ([Removing a device](#removing-a-device)) |
| `Matter.ReachabilityChanged` | `device_id: Matter.DeviceId`, `reachable: Bool` | A device stopped answering, or answered again |
| `Matter.PositionsChanged` | `endpoint: Matter.Endpoint`, `people: List<Matter.Position>`, `received_at: Instant` | The people a sensor can place moved, came or went ([Where people are](#where-people-are)) |

A device is unreachable when its `max_interval` passes with no report and Jadpo
can't reach it. Jadpo keeps trying, waiting one second at first and then up to
a minute. When the device answers, you get a `Changed` event for whatever
changed meanwhile.

#### Keeping readings

Values arrive in Jadpo's own types, so they go straight into a record. Here
each temperature is kept in a [time-series
entity](05-data.md#time-series-entities-on-timescaledb):

```jadpo check project=matter-readings file=domains/climate/entities/reading.jadpo hidden
/// A temperature a sensor reported.
entity Reading {
    id: Uuid
    endpoint: Matter.Endpoint
    taken_at: Instant
    temperature: Temperature
    policy: {
        create: [Access.system]
        read: [Access.authenticated]
    }

    time_series: {
        time: taken_at
        partition: 7d
    }
}
```

`domains/climate/actions/keep_reading.jadpo`:

```jadpo check project=matter-readings file=domains/climate/actions/keep_reading.jadpo
use climate/entities { Reading }

/// Keeps a temperature a sensor reported.
action keep_reading(report: Matter.TemperatureMeasurement.Changed) -> Unit {
    match report.state.measured_value {
        some(temperature) -> {
            Reading.create {
                set: {
                    endpoint: report.endpoint
                    taken_at: report.received_at
                    temperature: temperature
                }
            }
        }
        none -> {}
    }
}
```

`domains/climate/subscribers/keep_readings.jadpo`:

```jadpo check project=matter-readings file=domains/climate/subscribers/keep_readings.jadpo
use climate/actions { keep_reading }

/// Keeps each temperature the sensors report.
subscriber keep_readings {
    on: Matter.TemperatureMeasurement.Changed
    run: keep_reading(event)
}
```

`measured_value` is optional, since a sensor may have no reading, so `match`
handles both.

#### Presence and light

A presence sensor reports `Matter.OccupancySensing.Changed`. Its `occupancy` is
a set, which holds `occupied` while someone is there:

`domains/climate/actions/keep_sighting.jadpo`:

```jadpo check project=matter-readings file=domains/climate/actions/keep_sighting.jadpo
use climate/entities { Sighting }

/// Keeps whether someone is in view of a sensor.
action keep_sighting(report: Matter.OccupancySensing.Changed) -> Unit {
    Sighting.create {
        set: {
            endpoint: report.endpoint
            seen_at: report.received_at
            occupied: set.contains(
                report.state.occupancy,
                Matter.OccupancySensing.Occupancy.occupied
            )
        }
    }
}
```

```jadpo check project=matter-readings file=domains/climate/entities/sighting.jadpo hidden
/// Whether someone was in view of a sensor when it reported.
entity Sighting {
    id: Uuid
    endpoint: Matter.Endpoint
    seen_at: Instant
    occupied: Bool
    policy: {
        create: [Access.system]
        read: [Access.authenticated]
    }
}
```

```jadpo check project=matter-readings file=domains/climate/subscribers/keep_sightings.jadpo hidden
use climate/actions { keep_sighting }

/// Keeps what each presence sensor reports.
subscriber keep_sightings {
    on: Matter.OccupancySensing.Changed
    run: keep_sighting(event)
}
```

- **The sensor waits before it says no one is there,** for its `hold_time`.
  Change it with `home.occupancy_sensing.write_hold_time(endpoint, 30s)`,
  within its `hold_time_limits`.
- **How sensitive it is** is `BooleanStateConfiguration`'s
  `current_sensitivity_level`, on sensors that let you choose.
- **A light sensor** reports `Matter.IlluminanceMeasurement.Changed`, its
  `measured_value` an `Illuminance`. `0lx` means it is too dark for the sensor
  to measure, and `none` that it has no reading.

#### Where people are

Some presence sensors also say where in the room each person is. List
`Matter.PositionsChanged` in `events:`, and Jadpo asks every sensor on the
connection that can say it. Matter 1.6 has no standard way to, so each maker's
sensors use their own, which Jadpo turns into the same event:

| `Matter.Position` field | Type | Holds |
|---|---|---|
| `number` | `Int` | The sensor's number for the person while it follows them |
| `across` | `Length` | How far they are to one side of the sensor, or to the other when it is negative |
| `away` | `Length` | How far they are out in front of it |

`people` lists everyone the sensor places now, so its length is how many there
are, and it is empty when there is no one. Jadpo has no areas of its own: your
app decides what a position means. Here one keeps whether anyone is by the
counter:

`domains/climate/actions/keep_whereabouts.jadpo`:

```jadpo check project=matter-readings file=domains/climate/actions/keep_whereabouts.jadpo
use climate/entities { Whereabouts }

/// Keeps how many people a sensor places, and whether any is by the counter:
/// within a metre to either side of the sensor, and two to three and a half
/// metres in front of it.
action keep_whereabouts(report: Matter.PositionsChanged) -> Unit {
    Whereabouts.create {
        set: {
            endpoint: report.endpoint
            seen_at: report.received_at
            head_count: list.count(report.people)
            by_counter: list.any(
                report.people,
                person -> person.across >= -100cm and person.across <= 100cm and person.away >= 200cm and person.away <= 350cm
            )
        }
    }
}
```

```jadpo check project=matter-readings file=domains/climate/entities/whereabouts.jadpo hidden
/// How many people a sensor placed, and whether any was by the counter.
entity Whereabouts {
    id: Uuid
    endpoint: Matter.Endpoint
    seen_at: Instant
    head_count: Int
    by_counter: Bool
    policy: {
        create: [Access.system]
        read: [Access.authenticated]
    }
}
```

```jadpo check project=matter-readings file=domains/climate/subscribers/keep_all_whereabouts.jadpo hidden
use climate/actions { keep_whereabouts }

/// Keeps where each sensor says people are.
subscriber keep_all_whereabouts {
    on: Matter.PositionsChanged
    run: keep_whereabouts(event)
}
```

- **A number isn't an identity.** A sensor may give someone a new number, or
  give theirs to someone else. Never decide who a person is by it.
- **Expect people who aren't there.** Walls, glass and metal reflect a radar
  sensor's signal, so it can place a second person where there is none. Don't
  rely on one report for anything that matters.
- **Placement decides how good positions are.** Mount the sensor at the height
  and angle its maker gives, then walk the room and compare what you get with
  where you were, which side is positive included.
- **Each event is the latest,** at most one every `min_interval:`. Shorten it
  to follow someone more closely.

Jadpo knows the location cluster of Aqara's sensors, `0x115FFC0C`, as on the
FP400. It was tried with one that wasn't mounted as its settings expect, and
areas worked out from its positions haven't been tried on a real sensor.

#### Keeping a plug's power

A metering plug's power is a `Power`, and is kept in the same way as a
temperature:

`domains/energy/entities/power_reading.jadpo`:

```jadpo check project=matter-readings file=domains/energy/entities/power_reading.jadpo
use energy/entities { PlugSocket }

/// What a socket was drawing when its plug reported.
entity PowerReading {
    id: Uuid
    socket_id: PlugSocket.id {
        on_delete: OnDelete.cascade
    }
    taken_at: Instant
    power: Power
    policy: {
        create: [Access.system]
        read: [Access.authenticated]
    }

    time_series: {
        time: taken_at
        partition: 7d
    }
}
```

```jadpo check project=matter-readings file=domains/energy/entities/plug_socket.jadpo hidden migrate=initial
/// A plug socket, and the part of a Matter device that measures it.
entity PlugSocket {
    id: Uuid
    endpoint: Matter.Endpoint {
        unique: true
    }

    policy: {
        read: [Access.authenticated, Access.system]
    }
}
```

```jadpo check project=matter-readings file=domains/energy/queries/socket_by_endpoint.jadpo hidden
use energy/entities { PlugSocket }

/// The socket a device's endpoint measures, if there is one.
query socket_by_endpoint(endpoint: Matter.Endpoint) -> PlugSocket? {
    from: PlugSocket
    where: PlugSocket.endpoint == endpoint
}
```

```jadpo check project=matter-readings file=domains/energy/actions/keep_power.jadpo hidden
use energy/entities { PowerReading }
use energy/queries { socket_by_endpoint }

/// Keeps what a socket was drawing when its plug reported.
action keep_power(report: Matter.ElectricalPowerMeasurement.Changed) -> Unit {
    match report.state.active_power {
        some(power) -> {
            match socket_by_endpoint(report.endpoint) {
                some(socket) -> {
                    PowerReading.create {
                        set: {
                            socket_id: socket.id
                            taken_at: report.received_at
                            power: power
                        }
                    }
                }
                none -> {}
            }
        }
        none -> {}
    }
}
```

```jadpo check project=matter-readings file=domains/energy/subscribers/keep_power_readings.jadpo hidden
use energy/actions { keep_power }

/// Keeps what each socket draws as its plug reports it.
subscriber keep_power_readings {
    on: Matter.ElectricalPowerMeasurement.Changed
    run: keep_power(event)
}
```

Its action reads `report.state.active_power`, a `Power?`. Energy used comes
from `Matter.ElectricalEnergyMeasurement`, as an `Energy`.

## Thread networks
<!-- topic: thread-networks -->

Thread is the low-power radio network that many battery devices use: sensors,
buttons, locks and radiator valves. A **border router** connects it to your
ordinary network.

| | Use it when |
|---|---|
| [A border router you have](#through-a-border-router-on-your-network) | You have an Apple TV, a HomePod, a Google Nest hub or similar |
| [A radio of Jadpo's own](#through-a-radio-of-jadpos-own) | You don't, or don't want to depend on one. You need a USB radio |

You can use [both at once](#both-at-once), and Jadpo can also be [the border
router](#jadpo-as-a-border-router) for its own network.

### Through a border router on your network

The border router announces the Thread devices behind it, and Jadpo reaches
them as it does a device on Wi-Fi. A Thread device shared from another app
needs only its code to pair.

**On Linux, check that the machine accepts the border router's routes:** set
the interface's `accept_ra` to 1, or 2 if the machine forwards packets, and
`accept_ra_rt_info_max_plen` to 64. If there is no route to a device, `jadpo
matter devices show` and the log say so, and name these settings.

A machine may have two interfaces on that network, such as Ethernet and Wi-Fi,
and take the route on either. If you set `interface:`, name the one the route
leaves by.

#### The network's dataset

To pair a Thread device straight out of its box, Jadpo needs the network's
credentials, called its **dataset**, in `thread: { dataset: }` ([Pairing a new
device](#pairing-a-new-device)). There are two ways to get it:

- **Paste it.** Many apps and border routers show the active dataset, as
  hexadecimal text. Run `jadpo config set home_thread_dataset`, which hides
  what you paste.
- **Fetch it.** Some border routers show a one-time code in their app for a few
  minutes. Run `jadpo thread dataset fetch home_thread_dataset` and type the
  code. It tries once, because border routers stop accepting codes after a few
  wrong ones. If anything goes wrong it writes nothing, and it never replaces a
  value you have.

The dataset is checked when you set it, and as the app starts: at most 254
bytes, all its parts there once, and each complete. An error names the part,
never its value. A **pending** dataset, for a change that hasn't happened yet,
is refused.

If the network's key or channel changes later, set the dataset again, or new
devices can't join. Devices already on it follow the change by themselves.

### Through a radio of Jadpo's own

With a USB radio, Jadpo is on the Thread network itself, as one of its routers:

```jadpo check project=matter-radio file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
            thread: {
                radio: config.thread_radio
                dataset: config.home_thread_dataset
            }
        }
    }
    events: {
        store: main
    }
}
```

```jadpo check project=matter-radio file=config.jadpo
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
    /// The credentials of the Thread network the radio is on.
    home_thread_dataset: Matter.ThreadDataset
    /// The radio's serial device.
    thread_radio: FilePath
}
```

```jadpo check project=matter-radio file=domains/lighting/entities/lamp.jadpo hidden migrate=initial
/// A lamp, and the part of a Matter device that switches it.
entity Lamp {
    id: Uuid
    endpoint: Matter.Endpoint {
        unique: true
    }

    policy: {
        read: [Access.authenticated]
        update: [Access.authenticated]
    }
}
```

- **`radio:`** is a `FilePath` setting with the radio's serial device. Use the
  name that doesn't change when you plug it in again. On Linux that is
  `/dev/serial/by-id/...`, not `/dev/ttyACM0`. On a Mac it is
  `/dev/cu.usbmodem...` for a dongle with USB of its own, and
  `/dev/cu.usbserial-...` for one behind a serial chip, such as a CP210x. The
  app's user must be able to read and write it, which on most Linux systems means
  being in the `dialout` group. Only one program can use the radio at a time.
- **`dataset:`** says which network the radio is on, and is required
  (`connection.key_missing`). To join the network your border routers run, use
  its dataset. To make a new network that only Jadpo reaches, run `jadpo config
  set home_thread_dataset --generate`. That chooses channel 15, 20 or 25, which
  fall between the channels most Wi-Fi uses.

**New devices** pair over Bluetooth, as above, and join the network in the dataset.

**On a network that a hub already runs,** devices register with the hub, and
Jadpo reaches them through it, [as
before](#through-a-border-router-on-your-network). On a network of its own,
devices register with Jadpo.

**If the radio is unplugged or resets,** the app keeps running. Jadpo looks for
it again, at least every 30 seconds, and is back on the network within a
minute. The log has `matter.radio_joined`, `matter.radio_refused` and
`matter.radio_lost`, with the reason.

**After the app restarts,** devices register again, which takes some tens of
seconds, or a few minutes after a crash.

#### Radios Jadpo works with

It needs a radio with OpenThread's radio co-processor (RCP) firmware, over USB
serial, at 460,800 or 115,200 baud:

- Nordic's nRF52840 dongle;
- sticks with Silicon Labs' EFR32MG21 or MG24;
- Espressif's ESP32-H2 or ESP32-C6.

Flash the radio with that firmware first. Zigbee firmware is refused, and so is
multiprotocol firmware. As the app starts, Jadpo checks that the device is
there, that it may use it and that nothing else is, then checks the firmware.
Each refusal says what it found and what to do.

[`jadpo thread`](14-tooling.md#jadpo-thread) shows the radio, its firmware, the
network, the channel, Jadpo's part in it and how many devices it reaches.

### Both at once

Jadpo uses its own radio for devices on its own network, and the border router
for the rest. If a device can be reached both ways, it uses the radio, and the
border router when the radio can't reach it.

If the radio is lost, those devices answer through the border router from the
next command on. They go back to the radio once it has worked for 15 seconds,
or longer if it keeps failing. A command that was under way isn't sent again
the other way, because it may have been done.

### Where Thread runs

Jadpo's own radio works on Linux and macOS. Being a border router needs Linux.
In a container, pass in the radio's serial device; a border router also needs
the host's network.

OpenThread is built into a deployable only when its connection names a radio,
and building it needs more than Rust ([What it compiles
with](14-tooling.md#what-it-compiles-with)). A released `jadpo` already has it,
for `jadpo dev`.

## Jadpo as a border router
<!-- topic: jadpo-as-a-border-router -->

With `border_router: true`, Jadpo connects its own Thread network to your
ordinary one, so phones and other controllers can reach its devices too. It
goes beside the radio:

```jadpo check project=matter-border-router file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        home: {
            driver: Driver.matter
            fabric: config.home_fabric
            domains: [lighting]
            thread: {
                radio: config.thread_radio
                dataset: config.home_thread_dataset
                border_router: true
            }
        }
    }
    events: {
        store: main
    }
}
```

```jadpo check project=matter-border-router file=config.jadpo hidden
config {
    /// The keys of the devices Jadpo controls, which `jadpo matter fabric new` makes.
    home_fabric: Matter.Fabric
    /// The credentials of the Thread network the radio is on.
    home_thread_dataset: Matter.ThreadDataset
    /// The radio's serial device.
    thread_radio: FilePath
}
```

```jadpo check project=matter-border-router file=domains/lighting/entities/lamp.jadpo hidden
/// A lamp, and the part of a Matter device that switches it.
entity Lamp {
    id: Uuid
    endpoint: Matter.Endpoint {
        unique: true
    }

    policy: {
        read: [Access.authenticated]
        update: [Access.authenticated]
    }
}
```

```jadpo check project=matter-border-router file=policy.jadpo hidden
use lighting

policy {
    actions: {
        lighting.check_devices: [Access.system]
    }
}
```

```jadpo check project=matter-border-router file=domains/lighting/actions/check_devices.jadpo hidden
use app { home }

/// Looks over the fabric's devices.
action check_devices() -> Unit {
    var page: Page<Matter.Device> = home.devices.list()
    if (list.count(page.items) == 0) {
        return
    }
}
```

```jadpo check project=matter-border-router file=domains/lighting/schedules/nightly_check.jadpo hidden migrate=initial
use lighting/actions { check_devices }

/// Looks over the devices each night.
schedule nightly_check {
    every: 1d
    run: check_devices()
}
```

Jadpo then:

- announces a route to the Thread network on your network, and an address range
  if no router there gives one;
- publishes each Thread device on your network, so others can find it;
- passes on what Matter needs between the two networks, and nothing else.

Write `true` or `false`, not a setting. It needs `radio:`
(`connection.key_missing`). Because it changes how your network routes, a
person must accept `home: NetworkChange.border_router`, and the network report
lists it.

Some code the app runs must reach the connection. Otherwise nothing would route,
and `border_router: true` is refused
([`connection.border_router_unused`](../errors/connection.border_router_unused.md)).

### What the machine needs

It needs Linux, two permissions (`CAP_NET_ADMIN` and `CAP_NET_RAW`) and a TUN
device, `/dev/net/tun`. Only the deployable that reaches the Matter connection
needs them ([Where it runs](#where-it-runs-2)). `jadpo build` lists them on its
`needs` line. A build on a Mac or on Windows is refused
(`deployable.target_unsupported`). `jadpo dev` is never a border router, and
needs none of this.

The deployable checks as it starts, and stops if anything is missing:

| Missing | Under systemd | In a container |
|---|---|---|
| `CAP_NET_ADMIN` or `CAP_NET_RAW` | `AmbientCapabilities=CAP_NET_ADMIN CAP_NET_RAW` | `--cap-add NET_ADMIN --cap-add NET_RAW`, its user root |
| A TUN device | `modprobe tun` | `--device /dev/net/tun` |
| Permission to open it | `DeviceAllow=/dev/net/tun rw` | `--device /dev/net/tun` |
| A netlink or a packet socket, in a unit that restricts them | `AF_NETLINK` and `AF_PACKET` in `RestrictAddressFamilies=` | Not restricted |
| IPv6, which Thread runs on | `sysctl net.ipv6.conf.default.disable_ipv6=0` | `--network host` |

It then makes a network interface, `jadpo0` or the next free number, and logs
its name (`matter.border_router_opened`). Linux removes the interface when the
app stops, however it stops.

### What it announces on your network

Once the radio is on its network, Jadpo gives the Thread network an address
range, and announces two things on yours:

- **A route** to the Thread network, of low preference, so another border
  router's route to the same range is used first.
- **An address range** for your own network, only if no router there gives one.
  When a router starts to, Jadpo takes its own back.

**It never offers a way to the internet,** so no other traffic comes to Jadpo.
If your router has IPv6 off, the machines on your network get private addresses
in Jadpo's range (`fd…`). They still use IPv4 for the internet.

**When the app stops,** Jadpo takes both back at once. After a crash they run
out within 30 minutes. If the radio is lost for less than a minute, nothing
changes. The ranges are the same after each restart, because they are worked
out from the Thread network's extended PAN ID, which is public.

**Which network.** The one on `interface:`. Without that, the only one the
machine is on or, of several, the one with the default route, leaving out those
made by containers and VPNs. With several and no default route, Jadpo announces
nothing and asks you to name one.

**What the machine's own settings must allow.** Jadpo changes none of them. If
your router gives the address range, the machine needs an address in it: set
`accept_ra` to 1, or 2 if the machine forwards packets. Without one, nothing
passes, and `jadpo thread` and the log say so
(`matter.border_router_unreached`). Other Linux machines need the settings
[above](#through-a-border-router-on-your-network) to take the route.

**With another router on the same machine,** such as `radvd`, Jadpo announces
nothing, and asks you to have that program announce the route.

**With other border routers on the same Thread network,** the network has one
address range. If a hub gives it, Jadpo leaves the range and the route to the
hub.

`jadpo thread` shows what is announced, or why nothing is. So does the log
(`matter.border_router_announced` and `matter.border_router_unannounced`).

### Which devices it publishes

A Thread device registers with one server on its network, for an hour or two at
a time. That is Jadpo, unless a hub already is. Jadpo publishes each Matter
device registered with it by mDNS, and removes it when it leaves or its
registration ends.

- **Only Matter's own services:** a device on a fabric (`_matter._tcp`), and
  one that can be paired (`_matterc._udp`).
- **Only under the names Matter makes,** which are digits, so no device can
  pass for a printer or for the machine Jadpo runs on.
- **Only its addresses in the Thread network's range,** and only while that
  range can be reached. If another border router gives the range, a router on
  your network must announce a route to it, and it must be a private range
  (`fd…`) not used on your network. Otherwise, `jadpo thread` and the log say
  so (`matter.border_router_unpublished`).
- **Within limits:** four names for an address, and 512 services in all.

**A device that was reset** normally has a new address, and registers at once.
If it comes back at its old one, it is refused until its old registration ends,
usually within an hour or two, and at most 27 hours. Restarting the app lets it
in the next time it tries.

**If another border router publishes a device,** Jadpo stops. It never takes a
name that something else answers to.

**When the app stops,** the devices are removed first. After a crash they are
gone within two minutes.

Jadpo shares mDNS's port, UDP 5353, with the machine's own mDNS, such as Avahi
or systemd-resolved. If another program won't share it, Jadpo is still a border
router but publishes nothing, says why, and tries again every ten seconds.

### What passes between the networks

Only this passes:

| From | To | What |
|---|---|---|
| A machine on your network | A Thread device | Matter (UDP, to port 5540 or one registered for that address), pings, and answers to what the device sent it |
| A Thread device | A machine on your network | UDP, but not to a network's own services, pings, and answers |

- **Ports.** A device can't open one below 1024, or 5683, 5684 or 61631, which
  carry the Thread network's own commands. It can't reach your network's
  services either: ports below 1024, and 1900, 5350, 5351 and 5353. Through
  those a device could ask your router to open your home to the internet.
- **Networks.** Only the network Jadpo announces on, by at most three of its
  address ranges. Nothing passes to or from the internet, a VPN or a container
  network.
- **The machine Jadpo runs on.** A Thread device can't reach it through Jadpo
  at any address it has. There is one short exception: just as the machine takes
  over an address that another machine had seconds before, a single packet to
  that address, UDP or a ping, may get through. TCP never does, so a device
  can't reach your database.
- **No TCP, and nothing sent to a group.** Another app must send a command to
  each device in turn.
- **No more than the radio can carry:** half of it for any one address, and an
  eighth for pings and errors. This keeps one busy machine from using it all. A
  hostile machine on your network could still slow or stop others' messages to
  the devices, but could do nothing else this way.

This is stricter than many hubs, which let your whole network reach every port
of a Thread device. A device may trust whatever reaches it over Thread, and no
Matter app needs more.

Jadpo passes the packets on itself. It doesn't turn on Linux's own forwarding,
and changes no firewall rule, so nothing passes once the app has stopped.

#### Things to know about your network

- **Your firewall.** What comes in for the Thread network doesn't go through
  the machine's firewall; the rules above apply. What Jadpo sends goes through
  its `OUTPUT` rules. If the machine forwards IPv6 and its firewall *rejects*
  packets, other machines may be told the devices can't be reached. Have it
  drop what is for the range `jadpo thread` shows as `route`.
- **Another program on the same machine,** such as a second Matter controller,
  finds the devices but can't reach them. Run it on another machine, or share
  the device with it through a hub.
- **A machine with no IPv6** can still be reached by a Thread device (NAT64),
  for UDP and pings, when the device writes first. The machine sees Jadpo's
  address as the sender, so if it trusts that address, it trusts every Thread
  device. There can be 8 such exchanges for each device and 64 in all, and one
  ends after two quiet minutes.

#### When a device is found and doesn't answer

`jadpo thread` says how far its packets get:

| `jadpo thread` shows | Then |
|---|---|
| `passed  0 to devices` | The other machine has no way to the Thread network. On it, `ip -6 route` should list the range shown as `route`. A phone or hub takes it by itself, and Linux [when it is set to](#through-a-border-router-on-your-network) |
| `refused` with `to or from elsewhere` | It is on another network than Jadpo, such as a guest one |
| `refused` with `not Matter's` | It asks for something that isn't Matter |
| Packets to devices and none from them | The device doesn't answer: `jadpo matter devices` says whether it answers Jadpo |

### What its permissions reach

Only the border router's own thread has the two permissions. The parts that
answer requests or read the radio don't, and neither do programs the server
starts. Jadpo gives the permissions up everywhere else before it does anything.

If the server is root in a container, keep `CAP_SETPCAP`, which Docker gives by
default. Without it, programs the server starts would have both permissions.

## How the Matter controller works
<!-- topic: how-the-matter-controller-works -->

This is the detail behind [Matter devices](#matter-devices). You don't need it
to add a device.

### Pairing, step by step

1. **Finding the device.** Jadpo looks for the code's discriminator on the
   network (`_matterc._udp`) and over Bluetooth at once. It tries up to 16
   devices with that discriminator, one at a time, those on the network first.
   One that another code opens is passed over. One that doesn't answer has 11
   seconds at one of its addresses. Jadpo then searches again, and tries what it
   finds before the silent one's next address. Once every device has been tried,
   it searches for 12 seconds more. If it finds none, the pairing fails for the
   last one's reason.

   A device can be busy for up to a minute after someone else's pairing with it
   went quiet. Jadpo asks a busy one again up to seven times, after 2 seconds at
   first and 15 at most, and goes on searching for others meanwhile. A device
   that ends the session for another reason, before the passcode was tried, is
   asked twice more. All of this ends two minutes after the pairing began, apart
   from a try already under way.
2. **Opening a session** with the code's passcode. This is Matter's PASE
   session, used only for pairing. Jadpo accepts 1,000 to 100,000 rounds of key
   derivation, the range Matter allows. The pairing fails as `wrong_code` only
   when the device's answer shows that its passcode is a different one. A device
   that refuses before that has said nothing about the code.
   When several devices were tried, the pairing fails for the reason that says
   most about the code, so one that didn't answer never hides a wrong code.
3. **Arming the fail-safe.** The device agrees to undo everything unless
   pairing finishes within 60 seconds.
4. **Checking the device** ([Attestation](#attestation), [The trust
   store](#the-trust-store)).
5. **Giving it a certificate.** The device makes a key pair, and Jadpo issues
   the certificate, with a node id and no end date, since many devices have no
   clock. Node ids only go up, even after the database is restored from an
   older copy.
6. **Setting its access list.** Jadpo writes its own entry, as administrator,
   and touches no other app's.
7. **Reading what it is:** its maker, product and software, and each endpoint's
   device types, clusters and features.
8. **Giving it your network,** if it was found over Bluetooth. The time to join
   is the one the device asks for, from 20 to 60 seconds, plus the 60 above.
   Many devices drop Bluetooth as they join, so a lost answer here doesn't
   matter.
9. **Opening its normal session.** Jadpo finds the device on your network or
   its own Thread network (`_matter._tcp`), opens a CASE session with the new
   certificate, and sends `CommissioningComplete`, which ends the fail-safe. It
   then sets the connection's `label:` on the device.
10. **Saving its record,** in one transaction with `Matter.DeviceAdded`.

**If the server stops part-way,** the next one waits until the device has
undone the pairing, then fails it as `interrupted`. If `CommissioningComplete`
had been sent, the device may still hold the certificate, so Jadpo tells it to
forget your fabric, as a removal does.

### What is kept

These tables are in the database that `events: { store: }` names:

| Table | Holds |
|---|---|
| `jadpo_matter_devices` | Each device's record, its certificate, its state, `pairing`, `paired` or `removing`, whether it is reachable, the issuer and serial number of the two certificates its attestation was checked by, and when it was found revoked |
| `jadpo_matter_state` | Each subscribed endpoint's last state, by cluster, with the device's data version |
| `jadpo_matter_log` | The command log |
| `jadpo_matter_pairings` | Each pairing under way, never its code |
| `jadpo_matter_fabric` | The fabric's id and the next node id, which only grows |

Each change is saved together with the events it emits.

A device being removed is marked `removing` until it answers. If it is still
marked after two minutes, the server tells it again. If it doesn't answer, it
goes back to `paired`.

### Sessions and messages

- **Each device has one session,** opened with Jadpo's certificate, and resumed
  quickly after a short break. Jadpo follows a device that changes address. Up
  to 64 devices hold sessions at once; past that, the one idle longest is
  closed and reopened when needed.
- **Messages** go over UDP, and are sent again until the device acknowledges
  them, at the pace it asks for.
- **Commands to one device** go in the order you made the calls, and to at most
  16 devices at once. One slow device holds up no other.
- **What a device may send is limited.** An answer or report has at most 1,024
  messages and 65,536 values, nested 16 deep, and a report takes at most a
  minute. Jadpo keeps 256 attributes of a cluster and 64 endpoints of a device.
  An answer over the limits counts as lost, and a report over them ends the
  subscription, which is then opened again. Control characters are removed from
  text.

**On Jadpo's own Thread network:**

- **A device registers its address and services** (RFC 9665), signed with a key
  of its own. No other key can use its names until about a week after it was
  last heard from. Jadpo keeps up to 256 devices' registrations, each with 32
  services and 8 addresses. A registration only says where to look; the session
  proves who the device is.
- **A device also found on your ordinary network** is tried through the radio
  first, then over IP if that fails or takes more than a second and a half. If
  only IP worked, IP is tried first for a while: a minute, doubling to an hour.
  When a device changes route, the new session opens before the old one closes,
  and a request stays on the session it was sent on.

### Subscriptions

- **Each device has one subscription,** for every cluster `receiving:` lists,
  and for the device's own description, so changes to its endpoints or software
  are heard too.
- **Its first report has everything.** Jadpo compares it with what it kept.
- **Each event's id** is made from the device, the endpoint, the cluster and
  the version number the device gives its data, so a repeated report isn't a
  second event.
- **A subscription that lapses** is opened again. The device counts as
  unreachable once `max_interval` has passed, or an hour if it chose a longer
  one.
- **Whether a device can be reached** is kept with its record, so a restart
  emits nothing for one that still answers.

### The trust store

Each release has the lists that [Attestation](#attestation) checks against, in
two separate halves:

- **Production:** the authorities and keys approved in the CSA's ledger, the
  Distributed Compliance Ledger, and every certificate withdrawn under them.
- **Test:** the CSA's published test authorities, test key and withdrawn test
  certificates. A device that relies on any of these is a test device ([Test
  devices](#test-devices)).

The production half is read from the ledger when a release is made, not when a
device pairs, so pairing doesn't depend on the CSA's service. Each authority,
key and list is checked by its signature. A certificate that was once withdrawn
stays withdrawn. A release can't be made with a store more than 30 days old, so
its lists and makers are never older than that.

A list that can't be read, fails a check or is out of date is named in the
store, with the reason and the key id of the issuer it is for:

- **An out-of-date list** still counts, and causes no warning.
- **Any other list named there** refuses nothing. A device it may name pairs
  with a warning ([When a revocation list is
  missing](#when-a-revocation-list-is-missing)). It may name a device when its
  issuer's key id is in either of the device's certificates. If the store has no
  key id for the list, it may name any device from that vendor.

The checks run in this order, and the first that fails refuses the device:

| Check | If it fails |
|---|---|
| **The certificates:** each in the form Matter requires, valid now, and signed by the next, up to an authority in the store, with matching vendor and product | `attestation` |
| **Withdrawal:** neither of the device's certificates is on a list | `revoked` |
| **The challenge:** the device signed the random value Jadpo sent, in this session | `attestation` |
| **The certification:** signed by a key in the store, for this vendor and product | `attestation` |
| **A test device,** without `test_devices: true` | `test_device` |

The log and `jadpo matter pair` name the check that failed, such as `the
intermediate certificate has expired`.

## How queues are received
<!-- topic: how-queues-are-received -->

This is the detail behind [Queues](#queues). See also [The Cloudflare Queues
driver](#the-cloudflare-queues-driver) and [The Kafka
driver](#the-kafka-driver).

### When a message is acknowledged

Its id, its event and a delivery for each subscriber are saved together, and
then the message is deleted from the queue. Subscribers run afterwards, with
their usual retries. A repeat is deleted and does nothing. Ids are kept for 30
days.

### Messages that can't be kept

| Reason | Means |
|---|---|
| `unlisted_type` | Its type isn't in `events:` |
| `unreadable` | It isn't JSON, has no id or type where you said, or doesn't fit its event |
| `too_large` | Its event is over 64 KB |

Such a message is deleted from the queue and held whole, in
`jadpo_parked_messages`. `jadpo deliveries` lists it as `failed`. `retry` has
it read again, with the build running then, and `dismiss` sets it aside, to be
deleted after 30 days.

If the database can't take a message now, the message stays on the queue, which
sends it again. One that keeps failing goes to the queue's own dead-letter
queue.

### Reading a message

The body is JSON. The id is the text or whole number at `id_at:`, and the type
is the text at `type_at:`, matched with each event's `wire_name:`. The rest
fills the event's fields, and members it doesn't declare are ignored.

In `events:`, name your app's own event after a `use` line in `app.jadpo` (`use
stock/events { OrderShipped }`), or a package's public one as `Package.Event`.
With `type_at:`, each needs a different `wire_name:`. Without it, list one
event. Anything else is `receiving.invalid`. With no database to keep events
in, it is `event.store_required`.

An app that receives a queue checks it at least every 10 seconds, ten messages
at a time, up to ten times while batches come back full. On Workers, Cloudflare
hands over batches instead.

### How a package provides `receiving`

`provides/receiving.jadpo` has `provide receiving`, with two parts:

| Part | Keys |
|---|---|
| `receive:` | `call:`, `input:`, `messages: response.<field>`, `body: item.<field>`, `handle: item.<field>` |
| `acknowledge:` | `call:`, and an `input:` that uses `message.handle` |

Each `input:` is written by the operation's own field names. A value is
`settings.<name>`, text, a whole number or a flag. Every required field must be
given, and the body and handle must be text. An operation with its own
`decode:` can't be used. Mistakes are `package.provider_invalid`.

If a provider leaves out an optional member, it reads as `none`, as when SQS
sends no `Messages`.

### How a package provides `publishing`

`provides/publishing.jadpo` maps `publish:` onto one operation. Its `input:`
can use:

- `event.message`, the JSON to send ([Publishing events
  outward](12-jobs-and-events.md#publishing-events-outward)), in a text field
  or as `Bytes`. It must be used somewhere;
- `event.id` and `event.type`, in text fields;
- `settings.<name>`, or a value written there;
- a nested block, for an object, or for the one item of a list.

This is the SQS package's:

```jadpo fragment
// packages/amazon_sqs/v2012_11_05/provides/publishing.jadpo
provide publishing {
    publish: {
        call: messages.send_message
        input: {
            queue_url: settings.queue_url
            message_body: event.message
        }
    }
}
```

Pub/Sub takes a list of messages with Base64 data, so its mapping has
`messages: { data: event.message }`. Cloudflare Queues' HTTP API takes `body:
event.message` with `content_type: "text"`.

### Amazon SQS

Install `AmazonSqs.v2012_11_05` with `jadpo package add`. It can receive and
publish.

Two things in the package format exist for AWS, and you can use them in a
package of your own:

- **`Protocol.aws_json`** sends each call as a `POST`, and names the operation
  in `X-Amz-Target: <target>.<Operation>`, so `receive_message` is
  `ReceiveMessage`. A failure's code comes from AWS's error type:
  `com.amazonaws.sqs#QueueDoesNotExist` is `queue_does_not_exist`.
- **`CredentialScheme.aws_sigv4`** signs each request with AWS Signature
  Version 4. The connection gives `credential: { key_id: config.<name>  secret:
  config.<name> }`, where the secret is a secret setting
  (`connection.value_invalid`). The region comes from the host,
  `<service>.<region>.amazonaws.com`, and is `us-east-1` for any other host,
  such as a local emulator. The SQS connection gives its address with `host:`.

In `provider.jadpo`, `aws: { service: target: }` names the service and the
prefix. `aws_json` needs `target:`, and `aws_sigv4` needs `service:`
(`package.provider_invalid`).

## Webhook replies, handshakes and further signature schemes
<!-- topic: webhook-replies-handshakes-and-further-signature-schemes -->

This is the detail behind [Webhooks that need a
reply](#webhooks-that-need-a-reply) and [Handshakes](#handshakes).

### Three more signature schemes

**`SignatureScheme.twilio`** checks `X-Twilio-Signature`, an HMAC-SHA1 under
the auth token, which is the connection's secret. It covers the address Twilio
called, always as `https://`, and each form member in order. It has no time, so
an old webhook isn't refused, but a repeat is dropped by its id. The body is a
form, so places and fields name form members, such as `event_id: "CallSid"`.

**`SignatureScheme.slack`** checks `X-Slack-Signature: v0=<hex>`, an
HMAC-SHA-256 of `v0:<X-Slack-Request-Timestamp>:<body>` under the signing
secret. A time more than five minutes out is refused.

**`SignatureScheme.sns`** checks the message's own `Signature` with AWS's
certificate.

- **The connection's `secret:` is the topic's ARN.** Any AWS account can have
  SNS sign a message from its own topic, so a message from another topic is
  refused.
- **The certificate is fetched only from `https://sns.<region>.amazonaws.com`**
  (or `.amazonaws.com.cn`), at a public address, with no redirect, and kept for
  a day. If it can't be fetched, the answer is `503`, and SNS sends the message
  again.
- **Late messages are accepted,** since SNS keeps the first time when it
  retries. One signed 30 days ago or more is refused.
- **If `Message` holds JSON, it is read as JSON,** so places can reach inside
  it (`"Message.type"`).
- **Anything but a `Notification`** has no event, and is answered `204`.

> Microsoft Graph's own check on a notification, its `clientState`, can't be
> used yet.

### Handshakes

| `handshake:` | What Jadpo does |
|---|---|
| `WebhookHandshake.sns` | Checks the signature and the topic, then visits the confirmation address on SNS's host. Answers `204`, or `503` if that failed |
| `WebhookHandshake.slack` | Checks the signature, then answers `200` with `{"challenge": ...}` |
| `WebhookHandshake.microsoft_graph` | Answers with the `validationToken` from the address, as plain text. Graph doesn't sign this. A token over 1,024 characters, or with control characters, is `400 invalid_request` |

SNS's needs `SignatureScheme.sns`, and Slack's needs `.slack`
(`package.provider_invalid`).

### Setting up a reply

`reply:` in a package's event names an `Object` of the package's own
(`package.wire_invalid`). No event can have a field called `reply`
(`type.reserved_field_name`).

In the connection, `replies:` has an entry for each such event, by its name in
lower_snake_case. Its value is `<domain>.<action>`, with a `use` line for the
domain. The action takes the event and returns the reply type.

| Mistake | Error |
|---|---|
| An event that needs a reply has no entry | `connection.key_missing` |
| An entry for an event that doesn't need one | `connection.key_invalid` |
| A value that isn't such an action | `connection.value_invalid` |
| A subscriber to such an event | `subscriber.event_invalid` |
| The action reaches something that `Access.system` may not | `policy.system_grant_missing` |
| The reply shows, or was decided by, something not everyone may read | `policy.output_field_unproved` ([Field restrictions](09-policy.md#field-restrictions)) |

### Answering

The action runs as the system, in its own transaction, and reaches no tenant's
records. Its reply is sent as `200`, and kept with the event's id.

| A repeat arrives | It gets |
|---|---|
| After the reply | The same reply |
| While the action is running | `409 conflict`, for up to a minute |
| After a minute, when the server stopped before replying | The action runs again |

If the action fails, nothing is kept, so the provider's retry runs it again. A
failure is answered as a route would answer it, and a fault is `500`.

The action can therefore run twice, if the server stops after it commits and
before the reply is kept.

### Replies in XML, in detail

`reply_format:` is `ReplyFormat.json` by default, or `ReplyFormat.xml`
([Replies in XML](#replies-in-xml)).

- **Names** must be valid in XML: a letter or `_`, then letters, digits, `_`,
  `-` and `.`, with no `:`, and not starting `xml`
  (`package.wire_name_invalid`). Only a reply type can have a `wire_name:` of
  its own.
- **What can't be written as XML** is `package.wire_invalid`: a map, a list of
  lists, `Money` and other types with several members, `decode:` and `encode:`,
  `wire_parts:`, two text fields, and a text field beside child elements.
- **A character XML can't hold,** such as most control characters, is a fault,
  and the provider gets `500`.

Jadpo writes XML here, but never reads it. Twilio sends its webhooks as forms.

## Package actions and recipes
<!-- topic: package-actions-and-recipes -->

This is the detail behind [What package code may do](#what-package-code-may-do)
and [Recipes](#recipes).

### What a package's action may do

A mistake here is `package.action_invalid`, unless another error is named.

- **Call its own package's operations,** public or not, as
  `<resource>.<operation>(input)`. A function or a test can't
  (`effect.function_persistence`). The calls go through the connection your app
  used, with its credential, address, timeout and fake.
- **Pass on failures** with `attempt`, or handle them with `match`.
- **Not call another action,** its own package's included.
- **Not read a setting,** or use `sessions.*`, `magic_links.*` or
  `test_passkeys.*`. What the provider needs comes through the connection's
  `credential:`.
- **Not emit, if it is `public`.** One that isn't can emit the package's own
  events ([Package subscribers and recipes in
  `sample/`](#package-subscribers-and-recipes-in-sample)).
- **Not share a name with a resource.**

### Calling one from your app

Write `connection.<action>(...)`, from an action in a domain the connection
lists (`connection.domain_not_listed`). An action that isn't `public` is
`package.not_public`.

- **Map its failures** by their codes, as an operation's
  (`failure.attempt_required`). `timed_out:` can't be mapped, since there may
  be several calls.
- **Its changing calls count as yours,** towards the limit of 8 ([Several
  changing calls through a
  package](#several-changing-calls-through-a-package)). A package action with
  more than 8 is `step.too_many`, and can't be published.
- **In a test,** its code really runs, and `fakes:` can script any of the
  package's operations.

### Copying a recipe

`jadpo package recipe <package> <recipe> --into <domain>` copies the recipe's
files into one of your domains, unchanged. If a file is already there, nothing
is copied (`cli.package_arguments`). Then run `jadpo check` to see what to fit
to your app:

```text
Copied recipe track_parcels into domains/shipping
    domains/shipping/actions/track_parcel.jadpo
    domains/shipping/schedules/track_nightly.jadpo

recipe copied: Couriers.v1, track_parcels, 2 files

next: jadpo check  shows what to fit to the app
```

## Package subscribers and recipes in `sample/`
<!-- topic: package-subscribers-and-recipes-in-sample -->

### A package's subscriber

- **It hears** an event the provider sends: one with a `wire_name:`, in a
  package with `webhooks:`, public or not. Any other is
  `subscriber.event_invalid`.
- **It runs** one of the package's own actions (`subscriber.run_invalid`).
- **It works through the connection the webhook came in on.** If your app
  connects the package twice, the subscriber runs once for each webhook, with
  that connection's credential and address. It is called `subscriber
  <Package>.<name> <connection>`, as in `subscriber AcmePay.renewal payments`.

### Events a package makes

An action that isn't `public`, and that only the package's subscribers run, can
emit the package's own events. They need no `wire_name:` or `occurred_at`. A
`wire_name:` marks an event the provider sends, so emitting one is
`package.action_invalid`. In a package that receives webhooks, an event with
neither a `wire_name:` nor an action that emits it is
`package.wire_name_invalid`.

Your app's subscribers hear those that are `public`. The package's own
subscribers never do.

### Recipes in `sample/`

If a package has recipes, it needs a `sample/` app with one domain
(`publish.sample_missing`). `jadpo package check` copies each recipe into that
domain, compiles it and runs the recipe's tests. A recipe can use tables, and
the migrations and records it would need aren't asked for.

The bar's `recipes` row says how it went: `1 recipe compiles in sample/`, or `1
recipe, 2 tests pass`. Problems are shown at `recipes/<recipe>/<file>`, or
`sample/<file>` for one in the sample. Without a test database, or while the
package has errors, the row waits.

## How polls and `max_concurrent:` run
<!-- topic: how-polls-and-max-concurrent-run -->

This is the detail behind [Polls](#polls) and a connection's `max_concurrent:`.

### Declaring a poll

Each entry of `polls:` in `provider.jadpo` has three keys, all required
(`package.provider_invalid`):

| Key | Rule |
|---|---|
| `call:` | One of the package's operations. It takes no `input:`, changes nothing, and has no `decode:` of its own |
| `every:` | A minute or more |
| `emits:` | A `public` event of the package, with no `wire_name:`. Each of its fields must be in the answer, with the same name and type |

Only the event's fields decide whether the answer changed. So leave out
anything that changes every time, such as when the answer was fetched.

### Running

- **A poll runs only while one of your subscribers listens for its event,**
  once for each connection.
- **`polls: { <name>: <interval> }` on the connection** changes how often, to a
  minute or more (`connection.key_invalid`, `connection.value_invalid`).
- **The first answer is an event too,** so your app learns the current values
  at once.
- **Only one server calls the provider,** however many you run.
- **If a call fails,** it is retried as any call is, and the poll tries again a
  minute later.
- **It needs a database,** as webhooks do: the one `events: { store: }` names,
  or your only one (`event.store_required`).

### `max_concurrent:`

This is the most calls to make at once through a connection. A package sets it,
as a whole number of at least 1. Your connection can lower it, but not raise it
(`connection.value_invalid`), and can set one when the package doesn't.

- **It is counted for each running server.** On Workers it is counted for each
  isolate, and Workers runs many, so the total can be higher.
- **A retry doesn't hold a place while it waits.**
- **When every place is taken,** a call waits, a route's within its deadline. A
  subscriber's delivery is put back and tried a second later, which doesn't
  count as one of its attempts, but does count towards `within:`.

## Enum values and failures through a package
<!-- topic: enum-values-and-failures-through-a-package -->

Write a package's enum values and failures through the package's name, as you
write its types.

- **An enum's value** is `AcmeCouriers.Window.morning`, everywhere: in code, a
  constant, a test's `fakes:`, or a `match`. A variant with fields is
  `Postcodes.v3.Round.shared { ... }`. The enum alone, `Postcodes.Round`, is
  `type.not_a_value`.
- **A failure in a `match`** is `AcmeCouriers.SlotTaken ->`, as it is in
  `fails` and `attempt`.
- **With two versions of a package,** add the version:
  `Postcodes.v3.Round.morning` or `Postcodes.v3.InvalidPostcode ->`. Leaving it
  out is `package.version_needed`, and writing it with only one version is
  `package.version_unneeded`.

Inside a package, its own names have nothing in front.

## What is built
<!-- topic: external-services-built (was errors-still-to-build) -->

| Feature | Status |
|---|---|
| The package format, names and the lock | Built. |
| The surface, `jadpo package show` and `jadpo package check` with the publishing bar | Built. |
| Installing: `add` from a folder or git, `update`, `remove`, `link` and `unlink` | Built. |
| What package code reads (`package.reads_app`), installed and the app's own integration | Built. |
| Connections to packages and the network report | Built. |
| Lazy loading, the package cache and two versions side by side | Built. |
| The OpenAPI importer, and the scoped review of an import's types | Built. |
| [Packages from other Jadpo apps](#packages-from-other-jadpo-apps): `add` in one step, `update` making one again, `jadpo check`'s alert when one is out of date and the called app's report of the calls a change breaks | Built. |
| Provider calls, decoding, `wire_parts:` and retries | Built. |
| A provider's failures read by `wire_status:` and `wire_name:` ([A provider's failures](#a-providers-failures)) | Built. |
| Encodings for quantities, money in major units, `Bool`, durations, percentages and `LocalTime` ([The built-in encodings](#the-built-in-encodings-wire)) | Built. |
| Walking a list operation's pages with `batches.each` or a file helper's write ([Pages of results](#pages-of-results)) | Built. |
| No transaction open during a call, and several changing calls in one action | Built. |
| Fakes, recordings and provider calls faked in development | Built. |
| The contract run, `jadpo test --kind contract` ([Tests and fakes](#tests-and-fakes)) | Built. |
| The `email` capability with SMTP and Resend | Built. |
| The `publishing` capability through a package: `provides/publishing.jadpo`, its suite, and SQS's `SendMessage` ([How a package provides a capability](#how-a-package-provides-a-capability)) | Built. |
| The `documents` capability through a package: `provides/documents.jadpo` and its suite ([How a package provides a capability](#how-a-package-provides-a-capability)) | Built. |
| Package actions, subscribers, recipes and polls | Built. |
| Webhooks as events, replies, handshakes, queues through a package, the Cloudflare Queues driver and the Kafka driver | Built. |
| Services (`runs:`) | Built ([How `jadpo dev` runs a service](#how-jadpo-dev-runs-a-service), [How a native deployable runs its services](#how-a-native-deployable-runs-its-services), [Services on Workers](#services-on-workers)). |
| OAuth grants | Partly built. Not built yet: walking a provider's list through a grant with `batches.each`, which is `toolchain.not_built_yet`; and acting as an OAuth provider. |
| A release's facts and change record in `jadpo package check` and `show`, the previous release's examples and tests run against the new code, and `jadpo package verify` with the fingerprints ([How they are worked out](#how-a-releases-facts-change-record-and-fingerprints-are-worked-out)) | Built. |
| [The verifier](#the-verifier): `jadpo package verify --serve`, its sandbox, the check of a commit's files and size, and its container image | Built, and running for the registry. |
| Publisher trust for third-party git packages | Built. |
| The registry protocol: its requests and answers, the log and its proofs, a local registry and the conformance test | Built. |
| The `jadpo` tool's side of the public registry: `add` and `update` checked against the log, `search`, `audit`, `publish` and `preview` ([How the registry commands work](#how-the-registry-commands-work)) | Built. |
| A package's publisher ([Names and publishers](#names-and-publishers)): `publisher:` in the index, on its surface and in its facts, the bar's `publisher` row, `jadpo package publish` and `verify --publisher`, the verifier's request and the registry's check of a release | Built. |
| [Starting a package](#developing-and-publishing-a-package): `jadpo package new`, and the bar's `licence` row refusing `Licence.proprietary` for `verify` and `publish` | Built. |
| The registry at jadpo.dev: publishing, installing by name, search, yanks, advisories and compatibility runs | Partly built. Anyone can search and install, but accounts for publishers are open only to a short list of people for now. Not built yet: compatibility runs against Jadpo's pre-releases; telling a publisher what `jadpo fix` would change; signed heads from jadpo.dev, and its key held in `jadpo`; and keeping and showing the reports from apps' contract runs. |
| The WebSocket driver | Built ([The WebSocket driver](#the-websocket-driver)). |
| The MQTT driver | Built ([The MQTT driver](#the-mqtt-driver)). |
| The Matter connection and its fabric | Built ([Matter devices](#matter-devices)). |
| Pairing and removing a Matter device on the network | Built, and tested with virtual devices: a light, a plug, a metering plug, a thermostat, a radiator valve, a temperature and humidity sensor, and a presence and light sensor ([Pairing Matter devices](#pairing-matter-devices)). |
| Matter device attestation | Built. All the checks are built, with the warning when a revocation list couldn't be read, and tried on three real certified devices ([Attestation](#attestation)). |
| Pairing a new Matter device over Bluetooth | Partly built. It works with a virtual device ([Pairing a new device](#pairing-a-new-device)). Not done yet: trying it with a real one, on a Mac with Apple's profile. |
| Sharing a Matter device, and a fabric's new intermediate key | Built ([Sharing a device, and its access](#sharing-a-device-and-its-access)). |
| Matter commands, reads and writes | Built ([Controlling Matter devices](#controlling-matter-devices)). |
| Matter device reports | Built ([What devices report](#what-devices-report)). |
| Where people are | Built, and tested with a virtual sensor ([Where people are](#where-people-are)). A real one's requests and answers were tried, but not areas worked out from its positions. |
| Thread through a border router on the network | Built, and tested with OpenThread's border router and a simulated radio ([Through a border router on your network](#through-a-border-router-on-your-network)). |
| A Thread radio of Jadpo's own | Built, and tested with OpenThread's simulated radio ([Through a radio of Jadpo's own](#through-a-radio-of-jadpos-own)). |
| Jadpo as a Thread border router | Partly built ([Jadpo as a border router](#jadpo-as-a-border-router)). Not done yet: its security review, and a trial with a real radio and devices. |
| Importers other than OpenAPI | Not built yet. |
| Choosing a provider when deploying | Not built yet. |
| Erasure at providers | Built ([Erasure at providers](15-personal-data.md#erasure-at-providers)). |

### Mistakes not reported yet

Every mistake this page describes is reported. Those with an error page of
their own are under [Errors](#errors). Two kinds are described elsewhere:
accepting a service's image (`acceptance.missing`,
[Acceptances](18-records-and-manifest.md#acceptances)), and something public
that reaches something private (`visibility.public_reaches_private`, [Project
layout and modules](01-project-layout-and-modules.md)). The `step.` errors are
in [Background work](12-jobs-and-events.md), and `effect.call_in_loop` is in
[Logic](03-logic.md).

## Errors

### Package errors

These are mistakes in the package format, its names and the lock.

Here is a correct installed library package, locked by its digest, and the app
that uses it:

```jadpo check project=p71-library file=app.jadpo
application {}
```

```jadpo check project=p71-library file=packages/postcodes/v2/package.jadpo
/// UK postcodes: reading them as people write them.
package Postcodes.v2 {
    licence: Licence.mit
    jadpo: "1.0"
}
```

```jadpo check project=p71-library file=packages/postcodes/v2/types/uk_postcode.jadpo
/// A UK postcode in standard form, such as "SW1A 1AA".
public type UkPostcode = Text {
    min_length: 5
    max_length: 8
}
```

```jadpo check project=p71-library file=packages/postcodes/v2/types/entered_postcode.jadpo
/// A postcode as someone typed it.
public type EnteredPostcode = Text {
    max_length: 20
}
```

```jadpo check project=p71-library file=packages/postcodes/v2/failures/invalid_postcode.jadpo
/// The text isn't a UK postcode.
public type InvalidPostcode = Failure {
    kind: FailureKind.invalid_value
}
```

```jadpo check project=p71-library file=packages/postcodes/v2/libraries/uk.jadpo
/// Reading UK postcodes.
public library uk {
    /// Reads a postcode in upper case.
    function tidy(entered: EnteredPostcode) fails InvalidPostcode -> UkPostcode {
        return attempt UkPostcode(text.upper(entered)) {
            invalid: InvalidPostcode
        }
    }
}
```

```jadpo check project=p71-library file=domains/intake/actions/read_postcode.jadpo
use packages/postcodes

/// Reads a customer's postcode.
action read_postcode(
    entered: Postcodes.EnteredPostcode
) fails Postcodes.InvalidPostcode -> Postcodes.UkPostcode {
    return attempt Postcodes.uk.tidy(entered)
}
```

```jadpo check project=p71-library file=domains/intake/actions/read_postcode.test.jadpo
use packages/postcodes

test "a postcode is read in upper case" {
    var postcode: Postcodes.UkPostcode = attempt read_postcode("sw1a 1aa")
    assert postcode == "SW1A 1AA"
    assert read_postcode("x") fails Postcodes.InvalidPostcode
}
```

```jadpo check project=p71-library file=jadpo.lock
// Generated by Jadpo from the installed packages; update it with `jadpo package add`, `update` or `remove`, never by hand.
record lock 1

package Postcodes.v2 version 2.1.0 path ../postcodes digest sha256:090b5925bc82196d1f2d740b45033e73c6c61db327970997997fb30c21d1b939
```

And here is an app's own integration, in the same format. It needs no lock:

```jadpo check project=p71-own file=app.jadpo
application {}
```

```jadpo check project=p71-own file=shared/providers/acme_couriers/v1/package.jadpo
/// Acme Couriers' booking API, written from its documentation.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=p71-own file=shared/providers/acme_couriers/v1/provider.jadpo
/// Acme Couriers' booking and tracking API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.acme-couriers.example"
        sandbox: "https://sandbox.acme-couriers.example"
    }
    credential: CredentialScheme.bearer
    idempotency: {
        header: "Idempotency-Key"
        window: 24h
        max_length: 255
        in_use: "idempotency_key_in_use"
        reused: "idempotency_key_reused"
    }
    error_code: "error.code"
}
```

```jadpo check project=p71-own file=shared/providers/acme_couriers/v1/resources/bookings.jadpo
public resource bookings {
    create: {
        method: HttpMethod.post
        path: "/v1/bookings"
        input: CreateBooking
        output: Booking
        changes: true
        idempotent: true
        failures: [SlotTaken]
        source: PackageSource.written
        docs: "https://docs.acme-couriers.example/api#create-booking"
    }
}
```

```jadpo check project=p71-own file=shared/providers/acme_couriers/v1/types/create_booking.jadpo
/// What booking a collection takes.
public type CreateBooking = Object {
    postcode: Text {
        personal: PersonalData.contact
    }
    slot: Text {
        personal: none
    }
}
```

```jadpo check project=p71-own file=shared/providers/acme_couriers/v1/types/booking.jadpo
/// A booked collection.
public type Booking = Object {
    id: Text
    collect_at: Instant
}
```

```jadpo check project=p71-own file=shared/providers/acme_couriers/v1/failures/slot_taken.jadpo
/// The collection slot was taken first.
public type SlotTaken = Failure {
    kind: FailureKind.conflict
    message: "The collection slot is no longer available."
}
```

- [`package.index_invalid`](../errors/package.index_invalid.md)
- [`package.name_mismatch`](../errors/package.name_mismatch.md)
- [`package.emails_folder`](../errors/package.emails_folder.md)
- [`package.provider_invalid`](../errors/package.provider_invalid.md)
- [`package.provider_missing`](../errors/package.provider_missing.md)
- [`package.provider_translations`](../errors/package.provider_translations.md)
- [`package.reserved_name`](../errors/package.reserved_name.md)
- [`package.name_taken`](../errors/package.name_taken.md)
- [`package.not_public`](../errors/package.not_public.md)
- [`package.reads_app`](../errors/package.reads_app.md)
- [`package.action_invalid`](../errors/package.action_invalid.md)
- [`package.not_locked`](../errors/package.not_locked.md)
- [`package.not_installed`](../errors/package.not_installed.md)
- [`package.digest_mismatch`](../errors/package.digest_mismatch.md)
- [`package.licence_not_allowed`](../errors/package.licence_not_allowed.md)
- [`package.own_source_invalid`](../errors/package.own_source_invalid.md)
- [`package.decode_reports_invalid`](../errors/package.decode_reports_invalid.md)
- [`package.version_needed`](../errors/package.version_needed.md)
- [`package.version_unneeded`](../errors/package.version_unneeded.md)
- [`package.operation_invalid`](../errors/package.operation_invalid.md)
- [`package.wire_invalid`](../errors/package.wire_invalid.md)
- [`package.wire_name_invalid`](../errors/package.wire_name_invalid.md)
- [`package.standard_candidate`](../errors/package.standard_candidate.md)


### Installing errors

> The installing commands report these, and change nothing when they do; `jadpo
> check` and `jadpo test` report a link in CI, and `jadpo check` a call another
> app makes that a change breaks. Like the publishing errors below they come
> from running a command, so [Command errors](14-tooling.md#command-errors)
> lists them too.

- [`install.surface_mismatch`](../errors/install.surface_mismatch.md)
- [`install.fetch_failed`](../errors/install.fetch_failed.md)
- [`install.in_use`](../errors/install.in_use.md)
- [`install.link_refused`](../errors/install.link_refused.md)
- [`install.call_broken`](../errors/install.call_broken.md)


### Recording errors

> `jadpo test` reads every recording of the app's
> own integrations as its operation's output, its placeholders filled,
> through the package's own decoders, each as a test of the `recording`
> kind ([Kinds of test](13-testing.md#kinds-of-test)), and the publishing
> bar does the same as its `decoders` row. `jadpo package record` reports
> `recording.refused` and `recording.failed`, which
> [Command errors](14-tooling.md#command-errors) lists.

- [`test.recording_undecodable`](../errors/test.recording_undecodable.md)
- [`test.round_trip_failed`](../errors/test.round_trip_failed.md)

### Contract run errors

> `jadpo test --kind contract` reports these once its cases have run
> ([Tests and fakes](#tests-and-fakes)); it refuses a connection it can't
> hold to the sandbox before anything is sent, as `test.contract_refused`,
> which [Command errors](14-tooling.md#command-errors) lists.

- [`test.contract_uncovered`](../errors/test.contract_uncovered.md)


### Publishing errors

> `jadpo package check` and `jadpo package verify` report these, every path
> relative to the package's folder, and only `verify` reports
> `publish.stale_files`, since `check` writes those files; `jadpo check`
> never does, since the app's own integrations skip the bar.

- [`publish.description_missing`](../errors/publish.description_missing.md)
- [`publish.type_unreviewed`](../errors/publish.type_unreviewed.md)
- [`publish.breaking_change`](../errors/publish.breaking_change.md)
- [`publish.example_missing`](../errors/publish.example_missing.md)
- [`publish.example_failed`](../errors/publish.example_failed.md)
- [`publish.sample_missing`](../errors/publish.sample_missing.md)
- [`publish.changelog_missing`](../errors/publish.changelog_missing.md)
- [`publish.behaviour_changed`](../errors/publish.behaviour_changed.md)
- [`publish.stale_files`](../errors/publish.stale_files.md)
- [`publish.file_not_allowed`](../errors/publish.file_not_allowed.md)
- [`publish.too_large`](../errors/publish.too_large.md)
- [`publish.publisher_missing`](../errors/publish.publisher_missing.md)
- [`publish.publisher_mismatch`](../errors/publish.publisher_mismatch.md)
- [`publish.licence_proprietary`](../errors/publish.licence_proprietary.md)


### Connection errors

> A connection to a package is checked against what the package takes
> and needs.

- [`connection.package_unknown`](../errors/connection.package_unknown.md)
- [`connection.key_invalid`](../errors/connection.key_invalid.md)
- [`connection.key_missing`](../errors/connection.key_missing.md)
- [`connection.value_invalid`](../errors/connection.value_invalid.md)
- [`connection.domain_not_listed`](../errors/connection.domain_not_listed.md)
- [`connection.asks_not_granted`](../errors/connection.asks_not_granted.md)
- [`connection.scope_not_requested`](../errors/connection.scope_not_requested.md)
- [`connection.on_behalf_of_missing`](../errors/connection.on_behalf_of_missing.md)
- [`connection.border_router_unused`](../errors/connection.border_router_unused.md)


### Time limit errors

- [`route.calls_past_deadline`](../errors/route.calls_past_deadline.md)
