---
title: External services
area: 11
status: decided
checked-with: this checkout's jadpo on every gate run
---

# External services
<!-- topic: external-services -->

[Call an outside API](../guides/06-call-an-outside-api.md) does the whole job, start to finish.

An external service is another company's API, such as Stripe, a courier
or another Jadpo app, that your actions call. You call it like an SDK:
`couriers.bookings.create(request)`. Jadpo makes the HTTP request, adds the
secret, picks the host, retries and reads the response. Your code never
builds a URL, sets a header or sees a raw response.

### What a typical app needs

Take a shop. This is what it needs from outside its own code, and what you
write for each:

| It needs | You write |
|---|---|
| A database | One connection in `app.jadpo`, to PostgreSQL |
| To send email | A connection to a mail server or a mail service such as Resend, and a type for each email |
| To keep uploaded files | A connection to one server's disk, or to an S3-compatible service, and a `File` field |
| To call a company's API, such as a courier's | A *provider package*, which describes that API; a connection to it; a call in an action |
| To hear back from that company | A webhook secret on that connection, and a subscriber |
| To share pure helpers between apps, such as a postcode parser | A *library package*, which needs no connection |
| Feature flags, an audit trail, search | Nothing from outside: they are [built in](16-built-in-services.md), and keep their data in your database |

None of this uses Docker or Podman. Running a service such as Gotenberg in
a container beside your app is planned and isn't built yet:
[Running a service in a container](#running-a-service-in-a-container).

A provider package is Jadpo source that lists an API's operations, types,
failures and webhook events. It also says which calls change something,
which take an idempotency key (a value that lets the provider spot a
repeated request), how values are written on the wire, how errors and pages
of results come back and how webhooks are signed. You write each API's
package once, or install one someone has written, and your app connects to
it in `app.jadpo`.

| Topic | In short |
|---|---|
| How the pieces fit | One API called, start to finish; then what each word means, where each thing runs and what is built |
| [Running a service in a container](#running-a-service-in-a-container) ○ not built | A provider that is a container image Jadpo starts, through Docker or Podman |
| Kinds of package | Library (types, failures, pure functions) and provider (one API); the kind follows from what is inside |
| The golden rule | A package can do nothing the app cannot, and the app can do everything a package can |
| The format | `package.jadpo` (`licence:`, `jadpo:`), an optional `provider.jadpo`, folders laid out as `shared/` is, `public` as the API |
| Where packages live | Installed in `packages/<name>/<version>/`, committed, digest-checked, read-only; the app's own in `shared/providers/` |
| [Where they come from](#where-packages-come-from) ▲ partly | The registry at jadpo.dev by name, a folder, a git tag, the OpenAPI importer, or written by hand from the docs |
| The surface | `surface.jadpo_record`, generated and readable, pointing at each file; `jadpo package show` |
| Connecting | `connections:` in `app.jadpo`; built-in drivers are configured there, never packaged |
| Calling | `couriers.bookings.create(request)` and package actions such as `stripe.start_subscription(...)`, from actions only, failures mapped at the call |
| [Decoding](#decoding) | The package declares how values are written on the wire; the runtime decodes; the app translates |
| [Quantities and money sent as bare numbers](#quantities-and-money-sent-as-bare-numbers) | A quantity as a number in the unit `unit:` names; money as a decimal number of major units, never rounded |
| Package code | No state; package actions call only their own API; events only about the outside world; polls |
| Several calls in order | Each step recorded before it is sent, replayed on a rerun, stopped as `diverged` on any difference |
| Receiving | Webhooks, replies, handshakes and queues, each arriving as an event |
| [Matter devices](#matter-devices) ▲ partly | A Matter controller built in: devices paired from a code, commanded from actions, their reports arriving as events; Thread through a border router or a radio of Jadpo's own |
| [Acting for each user](#oauth-grants) ▲ partly | OAuth grants owned by one of the app's records; `on_behalf_of:` on every call |
| Capabilities | Only jobs Jadpo itself does, each whole (email, files, search and the rest); the provider chosen in `app.jadpo` |
| Development | Provider calls faked by default, let through to the sandbox by name, every call logged |
| Tests | A generated fake per package; scheduled contract runs against the sandbox |

## How packages, connections, capabilities and services fit together
<!-- topic: how-integrations-fit-together -->

Here is an app calling one outside API, with nothing left out: it books a
collection with a courier. Acme Couriers publishes no package, so the app
describes its API itself, in `shared/providers/`. With an installed package,
`jadpo package add` brings these package files and you write only the
connection, the setting and the action.

The connection goes in `app.jadpo`. `connections:` and its keys are built
in, `couriers` is your name for it, `AcmeCouriers.v1` is the package below,
and `shipping` is the domain whose actions may call it.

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

The secret and which of the courier's hosts to use are settings.
`ProviderEnvironment` is built in, and is `.sandbox` or `.live`.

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

The package names itself and says how the API is reached.

`shared/providers/acme_couriers/v1/package.jadpo`:

```jadpo check project=pieces-fit file=shared/providers/acme_couriers/v1/package.jadpo
/// Acme Couriers' booking API, written from its documentation.
package AcmeCouriers.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

`licence:` is required, and `Licence.proprietary` suits a package only your
app uses. `jadpo:` is also required: it is the lowest Jadpo version the
package says it needs, a major and minor number as text. Jadpo checks only that
form and compares the number with nothing yet, so `"1.0"` passes on every
release, even one before 1.0.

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

A *resource* is a group of the API's operations. This one has one operation,
which takes a `CreateBooking` and answers with a `Booking`, two types the
package declares. `changes: true` says the call changes something at the
courier. `idempotent: true` says the call is safe to send again, here because
repeating it books one collection, so Jadpo may retry it. `source:
PackageSource.written` tells whoever reviews the package that a person wrote
this operation from the courier's documentation, rather than importing it
([Provenance and confirmation](#provenance-and-confirmation)).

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

The action calls the operation through the connection. `use app` brings in
the connection, and `use shared/providers/acme_couriers` brings in the
package, whose public names are written `AcmeCouriers.<name>`.

`domains/shipping/actions/book.jadpo`:

```jadpo check project=pieces-fit file=domains/shipping/actions/book.jadpo
use app { couriers }
use shared/providers/acme_couriers

/// Books a collection with the courier, through its connection.
action book(request: AcmeCouriers.CreateBooking) -> AcmeCouriers.Booking {
    return couriers.bookings.create(request)
}
```

Run `jadpo records update` once, which writes down the hosts the app can reach,
then check the project:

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

The check passes. "To review" asks your agent to go through each type the
call reaches against the courier's documentation, then list it in
`reviewed:` in `provider.jadpo`; publishing the package needs every public
type listed. "Not yet confirmed" means no real answer from the courier
has been checked against the types you wrote, so they are only as right as what
you read. It doesn't fail the check, and `jadpo approval` shows a person what
ships unconfirmed. To confirm the call, put a sandbox key in `.env.local` and run `jadpo package record
couriers bookings.create --input '{"postcode": "M1 1AA"}'`, which calls the
sandbox once, checks the answer and keeps it as a recording in the package
([Provenance and confirmation](#provenance-and-confirmation)).

A database and mail are connections too. They use a *driver* built into Jadpo,
so there is no package to write. `email:` says which connection sends the
app's email, whichever provider it is, which makes email a *capability*.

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

### What each one is

| Term | What it is | Declared in | Runs |
|---|---|---|---|
| **Package** | Jadpo source shared between apps, laid out as `shared/` is. A *library package* holds types, failures and pure functions (`Postcodes.uk.parse`); a *provider package* describes one outside API: its operations, types, failures, webhook events and how it is reached ([Kinds of package](#kinds-of-package), [The package format](#the-package-format)) | `packages/<name>/<version>/` when installed; the app's own in `shared/providers/` | Compiled into the app and run in its process. A package is never a process, a container or native code of its own |
| **Provider** | The outside API a provider package describes: Stripe, a courier, another Jadpo app. The package's `provider.jadpo` says how it is reached | Nowhere in the app: it is the other end of the call | Wherever its owner runs it: on the internet (`hosts:`), or at an address a setting gives (`host:` on the connection) |
| **Connection** | One named entry in `connections:` in `app.jadpo`: a built-in driver (`driver: Driver.x`) or a provider package (`package: X.vN`), with its settings, its credential and the domains whose actions may call it. One connection is one resource: a database, a store of files, one account at a provider ([Connecting in `app.jadpo`](#connecting-in-appjadpo)) | `app.jadpo`, its values read from `config.jadpo` settings | Opened by the runtime, inside the app |
| **Driver** | Native code in Jadpo's runtime that speaks one protocol: PostgreSQL, SMTP, the disk, Cloudflare Queues, Kafka, OpenAI-compatible model servers, OpenID Connect, GitHub's sign-in, S3, Redis. Drivers arrive only with a Jadpo release, never in a package ([No presets, no dependencies](#no-presets-no-dependencies)) | `driver:` on a connection | Inside the app, talking to a server the operator runs |
| **Capability** | A job Jadpo itself does, with one API in app code whatever fills it: `database`, `email`, `files`, `ai` and the rest. One connection fills it: a driver, or a provider package whose `provides/<capability>.jadpo` maps the job onto its operations ([Capabilities](#capabilities)) | Chosen in `app.jadpo`: `email: { connection: mail }`, `store: sheets` on a `File` field | Wherever the connection that fills it runs |
| **Built-in service** | A backend feature Jadpo provides, so the app installs nothing: feature flags, rate limits, files, email, audit, search ([Built-in services](16-built-in-services.md)). Email, files and search do their outside work through a capability; flags, rate limits and audit keep their state in the app's own stores | Where [Built-in services](16-built-in-services.md) says: `flags.jadpo`, `rate_limit:`, `type X = EmailMessage`, `File` fields | Inside the app's runtime. It is a feature, not a process or a container |

A *service run by Jadpo* is a seventh term: a container Jadpo starts beside
the app for a provider package
([Running a service in a container](#running-a-service-in-a-container)).

### Two words that mean two things

**`runs:`** is one key with two jobs, depending on where it is written:

| Written on | It says | Looks like | Built |
|---|---|---|---|
| A deployable, in `app.jadpo` | Which background work that deployable runs ([`runs:`](14-tooling.md#runs-the-background-work-it-runs)) | `runs: [Trigger.schedules]` | Yes |
| A provider, in a package's `provider.jadpo` | The container Jadpo starts for that provider ([Running a service in a container](#running-a-service-in-a-container)) | `runs: { image: "…" port: 3000 }` | Yes, in `jadpo dev` and a native deployable |

**"Service"** has two meanings too. A *built-in service*, such as feature
flags, is part of Jadpo's runtime, inside the app's process. A *service run
by Jadpo* is a container beside it.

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

- **Code calls a provider's operations only through a connection**, from
  an action in a domain the connection lists: `couriers.bookings.create(...)`
  ([Calling](#calling)).
- **Code never names what fills a capability.** It writes an
  `EmailMessage` type or a `File` field, and `app.jadpo` picks the
  connection, so changing provider changes `app.jadpo` and its settings,
  never domain code.
- **One provider package can be both.** Resend's fills `email` through
  `provides/email.jadpo`, and the domains its connection lists can call its
  own operation, `emails.send`, as any provider's.
- **Packages fill capabilities and never invent them**, never bring a
  driver and never depend on another package.
- **Anything that keeps data is the operator's.** PostgreSQL and an SMTP
  server are reached through a driver at the address a setting gives; Jadpo
  never runs them. The operator may run them in Docker or anywhere else, and
  the app sees only the address.

### Where each runs

| | `jadpo dev` | `jadpo test` | Native deployable | Workers deployable |
|---|---|---|---|---|
| Library package | In process | In process | Compiled in | Compiled in |
| Provider package's calls | Faked by default, from its recordings or generated answers; operations named in `development: { sandbox: }` go to the sandbox, never live ([Provider calls in development](#provider-calls-in-development)) | Always faked; a test scripts answers with `fakes:` ([Tests and fakes](#tests-and-fakes)) | HTTPS to the live or sandbox host the connection's `environment:` picks, or to its `host:` | The same, through the Worker's `fetch` |
| Database, `Driver.postgres` | The address its setting gives, else a disposable PostgreSQL started from the machine's PostgreSQL tools | A copy per test on a disposable PostgreSQL, or on `JADPO_TEST_DATABASE_URL`'s server | The operator's PostgreSQL | The operator's PostgreSQL, through Hyperdrive |
| Email, by SMTP or a mail package | Caught in the dev inbox | Caught in `email.sent` | The SMTP server, or the mail package's API | The same; SMTP on port 587 only |
| Files | The disk driver, in `.jadpo/files/` | An in-memory store | The disk driver, on one server | The S3 driver; Workers has no disk |

`jadpo check` refuses a deployable whose target can't run a connection
it reaches, naming what to use instead: on Workers the disk and SMTP on
port 25 ([Capabilities](#capabilities), "Targets").

**An app needs no Docker or Podman** to be checked, tested, run in
`jadpo dev` or built. The disposable PostgreSQL comes from the machine's own
PostgreSQL tools, a native deployable is one binary
([A native deployable](14-tooling.md#a-native-deployable)) and a Workers
deployable is a Worker. Neither is an image.

### What is built of these

Of what this page describes, these aren't built yet: a service reaching
the hosts its connection grants; calling with an OAuth grant; the `cache`, `documents`,
`bot_check` and `scanning` capabilities; an outside engine for `search`; importers other than
`openapi`; and choosing a provider when deploying.

Of the built-in services, flags, rate limits, files, audit and search are
partly built, email is built, and documents, bot protection and the
`telemetry:` section aren't built yet. Each page's "What is built" table is
the record: this page's [What is built](#what-is-built) and
[Built-in services'](16-built-in-services.md#what-is-built).

## Running a service in a container
<!-- topic: running-a-service-in-a-container -->

A provider's API can be a stateless container image that Jadpo starts beside
your app, such as Gotenberg turning HTML into PDFs or ClamAV scanning uploads.
This is called a *service run by Jadpo*. Its package declares the image with
`runs:`, and Jadpo starts the container through Docker or Podman and hands
the connection the address. `jadpo dev` starts it, and a native
deployable starts and supervises its own. This `runs:`
isn't the one on a deployable, which
[lists its background work](14-tooling.md#runs-the-background-work-it-runs).

A package that runs its API as a container, and a connection that grants
its service the one host it asks for:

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

The connection gives no address: `jadpo dev` starts the image and hands
it one, and `jadpo test` answers its calls with the package's fake.

Here is Gotenberg's package and a connection to it, which fills the
`documents` capability ([PDFs](16-built-in-services.md#pdfs)). Gotenberg
answers with the PDF itself, which its operation reads whole
([An answer read whole](#an-answer-read-whole)):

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

`index_html` is a `Bytes` field spelt `index.html` on the wire, so the
body of parts sends the HTML as the file Gotenberg looks for, and
`pdf: response` reads the whole answer.

| `jadpo dev` | `jadpo test` | Native deployable | Workers deployable |
|---|---|---|---|
| Started as a container by `jadpo dev` | Never started: the package's fake answers | A container beside the app: `jadpo build` writes the configuration that runs it (Compose first), and the deployable starts and supervises it itself | None: Workers runs no containers, so the connection gives `host:` where the service is hosted elsewhere |

No built-in service starts a container, but one uses a service run by
Jadpo through its capability, as documents uses Gotenberg.

### Services

- **Only stateless services.** A service holds no data and has no volume,
  and each app instance runs its own copy, so many servers need nothing
  shared. Anything that holds data (PostgreSQL, Redis) is infrastructure
  the operator provides and the app reaches through a driver connection.
- **A service never starts until approved.** Installing shows the image, its
  digest and the hosts it asks for; the app names it on a connection, and a
  new or changed image needs a person's acceptance in the approval report
  before it runs, so an upgrade cannot swap in a different image unseen. The
  image's digest is written in the package source, which the package's own
  digest pins; an own integration in `shared/providers/` has no lock entry,
  and its image is listed the same way.
- **Outbound network needs the app's permission.** A package only asks
  (`asks:`); the service gets none of those hosts until the connection
  grants them (`outbound: [...]`), and a new grant is a new outside host,
  which needs a person's acceptance (`NetworkChange.host_added`). Until
  then `jadpo check` names the hosts asked for and the line that grants
  them. A granted host is reached through the app's egress gateway, and
  nothing else is ([How a service reaches the hosts it is
  granted](#how-a-service-reaches-the-hosts-it-is-granted)).
- **Four settings Jadpo always applies** when it creates a container: no
  outbound network unless granted, never privileged, no access to the
  host's disk, and no raw sockets, so one service can't fake another's
  address on the app's network and borrow its grants. Jadpo creates the
  containers itself, so there is no configuration to audit.
- **Reaching a service.** A package says only the port its service listens
  on inside its container, so two packages can both use 3000. Jadpo gives
  each app a private network that only it and its services are on, and
  hands each connection the address: the service's name on that network
  when the app runs in a container, or a loopback port the engine picked
  when it runs as a plain process. Nobody writes an address.
- **Jadpo is a client, never a container runtime.** It talks to whatever
  engine the machine has through the Docker-compatible API, which Docker and
  Podman both serve, and leaves pulling and isolation to it. The process
  running the services, `jadpo dev` or the deployable, starts one that
  stops again itself, so each restart is seen and counted. An app with no service never needs an engine; when one is needed and
  none is found, `jadpo dev` and the deployable say so and how to install
  one.
- **Docker stays behind the scenes.** [`jadpo services`](14-tooling.md#jadpo-services)
  lists each service (package, image, state, health, CPU and memory,
  restarts, uptime); `jadpo services start`, `stop` and `restart <name>`,
  `logs <name>` (`--follow`, `--since`) and `shell <name>` (development
  only) manage them, each with `--json`. They talk to the running app,
  `jadpo dev` or with `--deployable` a deployable, which supervises its
  services, never to the engine. A service's output joins the app's
  OpenTelemetry logs under its name, and a call to it appears in the
  request's trace as a provider call. You never write a Dockerfile or a
  Compose file.
- **Where services run.** `jadpo dev` starts the declared services, and
  tests keep using fakes. `jadpo build` writes the configuration that runs
  each one beside the app, Compose first. The native deployable supervises
  its services itself. On Workers, which runs no containers, a service is
  hosted elsewhere and the connection gives `host:`.

### How `jadpo dev` runs a service

`jadpo dev` finds the engine `DOCKER_HOST` names, else the first of the
sockets Docker, Docker Desktop, Podman, Colima and OrbStack listen on that
answers. For each connection to a package with `runs:` it makes the app's
network, `jadpo-<folder>-<8 hex digits of the project's path>`, pulls the
image by its digest when the engine doesn't hold it, and starts the
container afresh as `<network>-<connection>`, with its port published on
`127.0.0.1` at a port the engine picks. That address is handed to the
connection, so a call to the service goes there over plain HTTP, and the
call log names its source `service`. The ready screen's `services` row
gives each service's address or why it isn't running, with `--json` a
`services` list of each one's `connection`, `image`, `state` (`running`,
`waiting`, `no_engine`, `faked` or `failed`), `address` and `alert`.

The four settings are applied to every container it creates: the
network is a bridge with no address translation, so nothing beyond the
machine answers the service, while its published port still answers on
the machine; the container is never privileged and gains no new
privileges; it has no binds, mounts or volumes from elsewhere, so
none of the machine's disk; and it has no `NET_RAW` capability, so it
can't send packets with another container's address, which the egress
gateway goes by.

A service starts only once its image is accepted: an image the default
branch's network record runs, or one an acceptance lists as
`<connection>: PackageChange.service_image`. With nothing to compare with
(not a git repository, or a project new since its base) nothing is judged,
as `jadpo check` judges nothing, and it starts. Until then its calls answer
as a provider that is down, and an alert says how to accept it. `--fake
<connection>` keeps a service's connection faked and starts nothing. With
no engine, its calls answer as a provider that is down, and an alert says
to install and start Docker Desktop or Podman. Each save keeps the
services in step with the program: a new service starts, a changed image
replaces its container and a removed one stops. While the session runs it
supervises each service as a deployable does (below): one that stops by
itself is started again. Stopping `jadpo dev` removes every container it
started, and the network: a service holds no data.

### How a native deployable runs its services

`jadpo build` writes `compose.yaml` beside the binary of a native
deployable whose connections run services: each service as the deployable
starts it, its image pinned by digest, on the deployable's own network,
`jadpo-<app>-<deployable>`, as the container `jadpo-<app>-<deployable>-
<connection>`, with the four settings and its port published on
`127.0.0.1` at a port the engine picks. The names are the app's and the
deployable's as a Worker's are ([A Workers
deployable](14-tooling.md#a-workers-deployable)), so two apps on one server
never share a network. The build screen's `services` and `compose` lines
name them ([A native deployable](14-tooling.md#a-native-deployable)).

The deployable starts its services itself, through the engine
`DOCKER_HOST` names or the first socket that answers, as `jadpo dev`
finds one, after its stores are checked and before it listens, so its
first calls find them. A container already running the service's image
under its name, as `docker compose up` with that file leaves one, is used
as it is and left running when the deployable stops; any other is
replaced. While it serves, it checks each service every second and starts
one that stopped by itself, or whose health check failed, again after a
second, the wait doubling to a minute while it keeps stopping and back to
a second once it has run a minute. The engine's own restart policy stays
`no`, so every restart is the deployable's, counted and logged. A service
that can't start, with no engine or an image that can't be pulled, doesn't
stop the deployable: its calls answer as a provider that is down while it
keeps trying, so an engine that starts after the app is found. Once it
has stopped serving, it removes the containers it started and the network.

It logs what it does as `service.started`, `service.restarted` (with
`restarts`, `exit_code` and `why`: `exited`, `unhealthy`, `removed` or
`asked`), `service.failed` and `service.stopped`, its egress gateway's
`gateway.started` (with `address`, `hosts` and `adopted`) and
`gateway.failed` (with `message`), and each line a service
writes as `service.output` with its `service`, `stream` and `line`; all of
them go with the app's OpenTelemetry logs when `telemetry:` sends them
([What it logs](14-tooling.md#what-it-logs)). A call to a service is a
provider call in the request's trace, named by its connection and
operation, as any provider's is.

`jadpo services --deployable <name>` asks the running deployable, never
the engine, through a Unix socket only the app's user can reach, in the
folder `JADPO_SERVICES_SOCKETS` names, else `jadpo-services` in the
system's temporary folder ([`jadpo services`](14-tooling.md#jadpo-services)).

### Services on Workers

Workers runs no containers, so `jadpo check` refuses a Workers deployable
that calls a connection to a service until the connection gives `host:`,
a `Url` setting holding where the service is hosted
([`deployable.target_unsupported`](../errors/deployable.target_unsupported.md)).
With `host:`, Jadpo runs nothing for it: the Worker calls it as any API at
an address a setting gives, over HTTPS, and the service is the operator's
to run, under someone else's care, judged as any provider for erasure.
The same `host:` on a native deployable's connection points it at a
service run elsewhere.

### How a service reaches the hosts it is granted

A service reaches the hosts its connection's `outbound:` grants, by name
on ports 80 and 443, and nothing else, through the app's *egress
gateway*: two containers of an image each Jadpo release builds and
publishes, `ghcr.io/jadpo-dev/gateway` at the release's version, as it
does the verifier's. The service needs no proxy setting: it looks a
granted name up and connects, as it would anywhere.

- **The gateway** is on the app's network and holds every granted name
  there, so the engine's DNS gives the gateway's address for each of
  them. It is also the DNS of each service granted hosts, answering the
  granted names with its address and any other name as one that doesn't
  exist, so no other name is looked up beyond the machine. On port 443 it
  reads the name a TLS connection asks for from its first message and
  passes the connection through untouched, so TLS stays between the
  service and the host; on port 80 it reads the request's `Host`.
- **It checks who asks.** A connection is passed on only when the service
  it comes from, told by its address on the app's network, is granted the
  host it names. One service can't use another's grant, and a request
  with no name, another port, or an address in place of a name is closed.
- **Its way out** is on a network of its own with a way out,
  `<network>--egress`, which the gateway is on too, and it is the only
  container that connects beyond the machine. It takes connections from
  the gateway alone, looks the host up as the machine does, and connects
  only to its public addresses, never to this machine, its network or a
  cloud's metadata address, so a granted name can't be pointed back
  inside.
- **Neither holds anything.** Both are a single program of Jadpo's with
  no shell, started with every capability dropped, a read-only disk, no
  new privileges and forwarding off, so neither routes a packet. Each
  says what it refused on its output.

`jadpo dev` and a native deployable start the gateway before the first
service granted hosts, as `<network>--gateway` and `<network>--way-out`,
start it again when it stops and afresh when the grants change, and
remove it, and its network, with the services. `JADPO_GATEWAY_IMAGE` names
another image, a registry's mirror or one built from Jadpo's repository.
A gateway that can't start leaves its services running, reaching none of
their hosts, and `jadpo dev`'s alert or the deployable's `gateway.failed`
says why. The Compose file `jadpo build` writes runs the gateway too; the
one thing it can't say is a service's DNS, which the deployable sets to
the gateway's address, so a service Compose starts finds its granted
names the same way but isn't refused other names, which still lead
nowhere.

## Kinds of package
<!-- topic: kinds-of-package -->

A package is Jadpo code shared between apps. There are two kinds, written
in the same format:

| Kind | Contains | Used as |
|---|---|---|
| Provider | One API at one version: resources, operations, types, failures, events and how the API is reached; optionally package actions, subscribers, capability mappings and library functions | A connection: `stripe.payment_intents.create(...)` |
| Library | Types, failures and library functions under `shared/`'s rules: pure, no entities, no routes, no network | `Postcodes.uk.parse(text)`, `Postcodes.UkPostcode` |

A *resource* is a group of an API's operations, such as Stripe's
`payment_intents`. A *library* is a named group of pure functions.

Here is a whole library package and an action that uses it. It is the app's
own, so it sits in `shared/providers/`. A library package needs no connection:
any domain brings it in with a `use` line, and its public names are then
written `Postcodes.<name>`. `text.upper` and `text.trim` are built in.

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

A provider package is called through a connection instead:
[How the pieces fit](#how-packages-connections-capabilities-and-services-fit-together)
has a whole one.

### Which kind a package is

You don't declare the kind: it follows from what is inside. A package
with a `resources/` folder is a provider package, and you need a
connection to call its operations. One without is a library package. A
provider package's library functions can be called without a connection.

### What can be stored

A library package's types may be stored in entity fields and used in a
route's input and output. When an upgrade changes a stored type, the
change shows in the upgrade plan and the migration, as a change to one of
your own types does.

Everything in a provider package follows the provider rules, its library
types included. You may store only ids and plain values from it, and no
provider object or enum type may be part of a route's `Input` or
`Output`. The next version of the API is a new package, so your stored
data and your API must not depend on this one. Keep what you need from a
provider as ids, plain values and built-in types (money, countries, phone
numbers), or as your own types.

### What isn't a package

- **A feature isn't a package.** A whole slice of an app, such as
  invitations or billing, is never installed or copied in as a package.
  Your coding agent writes it from these pages, and the compiler catches
  the dangerous mistakes. Most of what other frameworks take from packages,
  such as sign-in, flags, audit, files and email, is built into Jadpo.
- **A driver isn't a package.** Anything that needs native code, such as a
  new database, a signing scheme or a wire format, comes only in a Jadpo
  release. Packages never carry native or WebAssembly code.

### Built in, or a library package

A thing is built into Jadpo when the compiler gains from knowing it: a
type that turns a mistake into a compile error, carries personal-data
marking, has a SQL or OpenAPI form or generated test values, or is a
security boundary the language should own. Money, countries, currencies,
languages, phone numbers, safe HTML and CSV are built in. Postcodes,
IBAN, VAT numbers, public holidays, repeating dates and QR codes are
packages.

### The golden rule

**A package can do nothing the app can't, and the app can do everything a
package can.** A package is a folder of an app's own code, published.

- Your app's own integrations in `shared/providers/` use the whole package
  format: `provider.jadpo`, `resources/`, `events/`, decoding and
  `provides/`. Its own types, failures, libraries, emails and translations
  live in `shared/` and its domains.
- The compiler treats `packages/` and `shared/providers/` alike. They
  differ only in where the code came from: the lock entry, the digest
  check, being read-only, and the bar a package passes to be published.
- The rule runs one way only. An app can do far more than a package:
  entities, actions over its data, routes, policy and emails.

## The package format
<!-- topic: the-package-format -->

A package is laid out as `shared/` is, so one set of rules covers the app
and every package, and the compiler checks a package as it checks
`shared/`.

Here is the smallest useful package: its index, one type, one library and a
test beside it. An app holds its own package like this in
`shared/providers/postcodes/v2/`. Published, the same files are a repository
of their own, and an app that installs it finds them in
`packages/postcodes/v2/`. `text.upper` and `text.trim` are built in.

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

A library package in full:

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

- **The index lists no files.** A file is named after what it declares, so
  the compiler finds a resource by name and loads only what the app uses.
- **A re-import rewrites only imported files.** Written libraries, actions
  and corrections survive.
- **A package's tests run when it is published**, not in every app's
  `jadpo test`; the digest guarantees the code is the code that passed.
- **No `emails/` folder.** Email templates, partials and layouts are the
  app's own, and an `emails/` folder in a package is a compile error.
- **Translations** are only in library packages, for their own messages
  and failures, laid out as a domain's
  ([Packages' text: groups, calls and the surface](10-configuration-and-time.md#packages-text-groups-calls-and-the-surface)).
  An app calls them as `Postcodes.translations.<message>(...)` and rewords
  them in its root `translations/`. Provider packages show users no text,
  because their failures are always mapped to the app's own, so they
  carry none.
- **`GUIDE.md`** is optional, and says how to use the package well. Every
  code example in it is compiled and run when the package is published,
  and `jadpo package show <name> --guide` prints it.

### The index: `package.jadpo`

Every package's index has the same form: `package Name.vN { }`, a `///`
description above it, and its keys. `licence:` names its licence, `jadpo:`
the lowest Jadpo version it says it needs, and `publisher:` who publishes it in
the registry, as a handle: `publisher: "@acme"` for `@acme/postcodes`. Nothing
compares `jadpo:` with the running Jadpo yet ([How the package format is
read](#how-the-package-format-is-read)).

A package only used by path or from git may leave `publisher:` out, since
nothing is published and no one is named. The publishing bar asks for it
([What publishing requires](#what-publishing-requires)).

The licence is one of `Licence.mit`, `.apache_2_0`, `.bsd_2_clause`,
`.bsd_3_clause`, `.isc`, `.mpl_2_0`, `.unlicense` and `.proprietary`.
Only a package installed from git, or made from another Jadpo app's API
([Packages from other Jadpo apps](#packages-from-other-jadpo-apps)), may
be `.proprietary`; the public registry refuses it
([`publish.licence_proprietary`](../errors/publish.licence_proprietary.md)). There is no `requires:`, because packages have no
dependencies, and no list of files.

```jadpo fragment
// packages/postcodes/v2/package.jadpo
/// UK postcodes: parsing, normalising and checking the outward code.
package Postcodes.v2 {
    publisher: "@acme"
    licence: Licence.mit
    jadpo: "1.0"
}
```

### How the API is reached: `provider.jadpo`

A package that describes an API has one `provider.jadpo`: a
`provider { }` declaration with a fixed set of keys. A package without
one is a library.

One package describes at most one API, because one API is one connection
with one set of hosts and credentials. A vendor with two APIs under
different credentials, such as Shopify's Admin and Storefront APIs, is two
packages.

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

**Where the API is comes from exactly one place:**

- `hosts:` when it is on the internet;
- `runs:` when Jadpo runs it;
- neither, when the app gives `host:` on the connection: another Jadpo
  app, a self-hosted product, or a service on Workers.

A connection's `host:` beside `runs:` means the service is already
running there, so Jadpo doesn't start it. A package with fixed `hosts:`
refuses a `host:`.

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

A few providers take their secret as a field of the request's body rather
than in a header: Cloudflare Turnstile, hCaptcha and Google reCAPTCHA each
read it from the form field `secret`. `CredentialScheme.form_field` sends
it there, the field `credential_field:` names:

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

- **The body is form-encoded**, so the scheme needs `protocol:
  Protocol.form_http`, and every operation sends a body: a `GET` or a
  `DELETE` would put the secret in the address, which is logged, so it is
  [`package.operation_invalid`](../errors/package.operation_invalid.md).
- **The field is the connection's**: an operation's input with a field
  of that spelling is `package.operation_invalid`, since the request
  would carry two values under one name. The secret goes last, after the
  input's fields.
- **It shows nowhere but the request.** The call log, a recording, a
  trace and a step's fingerprint show the body without the field, as no
  header's credential shows.
- `credential_field:` is 1 to 64 letters, digits, `_`, `-` and `.`;
  anything else, the field missing with the scheme, or given with
  another, is
  [`package.provider_invalid`](../errors/package.provider_invalid.md).

`idempotent: true` on an operation means it is safe to send again: with
the package's `idempotency:` block, because it takes the key; without
one, because repeating it as it is changes nothing (a `PUT` that
replaces, a `DELETE`). An operation of a connection whose credential is
an OAuth grant also names the scope it needs, `scope: "calendar.events"`.

Inside the package, its names are written bare. An app names them through
the package: `AcmeCouriers.Booking`, `AcmeCouriers.SlotTaken`. That holds
in a `match` arm too (`AcmeCouriers.SlotTaken -> ...`), and for an enum's
values, `AcmeCouriers.Window.morning`.

A failure's code, `slot_taken` from its name, is the provider's error
code. Jadpo reads it from the place in the response that `error_code:`
names. A failure can instead say the status its provider refuses with,
`wire_status:`, and the provider's own text for it, `wire_name:`
([A provider's failures](#a-providers-failures)).

### What is public

- **`public` marks the package's API**, as it marks what a domain offers
  other domains. A `public resource` and a `public action` can be called
  through the connection. Everything else can be called only by the
  package's own actions, subscribers and polls. As in an app, `public`
  goes on a library, never on a function: every function of a
  `public library` is public, and internal helpers such as decoders live
  in a library without `public`
  ([Project layout and modules](01-project-layout-and-modules.md)).
  Internal declarations may change freely between versions. An importer
  marks every resource public.
- **Everything reachable from the public surface is public**, and every
  compile checks it. A failure a public library's function `fails` with,
  a provider operation's `failures:` and the types in a public signature
  must themselves be public. Internal failures are mapped or handled
  before they leave a public declaration. A domain's public actions,
  queries and libraries follow the same rule.
- **A package's resources and actions share the connection's namespace**
  (`stripe.customers`, `stripe.start_subscription`), so a clash between
  them is an error in the package.
- **Names that differ only in case clash.** Each name becomes a file name,
  and a public type `DueDate` and a function `due_date` both become
  `due_date.jadpo`, so a search for one finds the other. That is
  [`naming.folded_collision`](../errors/naming.folded_collision.md), as in an
  app; rename one of them. A type beside the function or action in its own
  file, such as an input named after its action, is allowed.
- **Package events are public or not.** The app may subscribe to a
  `public` event; one without `public` reaches only the package's own
  subscribers, so a raw webhook a package enriches can stay internal while
  its enriched event is public. An importer marks webhook events public;
  subscribing to a package's non-public event is an error.

### No presets, no dependencies

**Built-in drivers are configured in `app.jadpo`, never packaged.** A
driver is native code in Jadpo's runtime that speaks one protocol.
PostgreSQL, Redis, SMTP, S3 and OpenID Connect are drivers. A
vendor that speaks one of them is that driver with the vendor's settings: Neon
is the PostgreSQL driver with its pooling mode, Gmail is the SMTP driver with
its host and port, and Cloudflare R2 is `driver: Driver.s3` with its host
and `region: "auto"`. A vendor with storage and an API is a driver
connection plus a package. A driver for one vendor comes in a Jadpo
release only where a flow needs native code.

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

- **Each driver's page lists the settings for common services**, so an
  agent looks them up rather than guessing: R2, Backblaze B2,
  DigitalOcean Spaces, MinIO and Amazon S3; Neon, Supabase and Amazon
  RDS; Upstash and Amazon ElastiCache; Gmail, Microsoft 365 and Amazon
  SES's SMTP; Google and Microsoft.
  Each is a working connection, checked with the pages' other examples.
  `jadpo check` warns when it recognises a host that is missing one of
  its settings.
- **Sign-in providers are connections.** Google, Microsoft and other
  OpenID Connect providers are `google: { driver: Driver.oidc  issuer:
  client_id:  credential: }` in `connections:`, named by
  `sign_in: { providers: [google, microsoft] }`. Google's and Microsoft's
  settings are in [Providers](08-identity.md#providers). GitHub and Apple
  aren't plain OpenID Connect, so they are the built-in `Driver.github`
  ([GitHub](08-identity.md#github)) and `Driver.apple`, which isn't built
  yet.

**Packages have no dependencies**: a package can't require another.

- The standard library holds the shared vocabulary, such as money,
  countries, currencies and phone numbers, which is what packages
  elsewhere mostly depend on each other for.
- Anything else is copied. A package that needs another's code includes a
  copy, checked and tested by the publishing bar like the rest of it.
- Two packages' types for the same thing are converted at the call,
  usually in one line.
- Installing a package is one folder and one line in the lock.

## Where packages live
<!-- topic: where-packages-live -->

`packages/` holds only packages you installed. Code your app's authors
wrote lives where the rest of their code lives, whatever kind it is:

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

- **Installed packages are committed** under `packages/<name>/<version>/`.
  Agents read them with the tools they already use, reviewers see an
  upgrade as an ordinary diff (its surface diff included), and CI needs no
  fetch step. A build never fetches anything.
- **Installed packages are read-only.** The compiler refuses one whose
  files don't match its digest in `jadpo.lock`. A digest is a fingerprint
  of the files, so any change to them shows.
- **Your app's own integrations live in
  `shared/providers/<name>/<version>/`**, in exactly the package format.
  They can have everything an installed provider can: types, failures,
  pure functions, decoding, recordings, fakes, `provide` mappings, actions,
  subscribers and services. Who may call one is still decided by the
  connection's `domains:` list.
- **A `use` line shows where a name comes from.** `use packages/postcodes`
  is always installed code, and `use shared/providers/acme_couriers` is
  the app's own. The only differences between the two are where the code
  sits, whether you can edit it and whether the publishing bar applies. So
  replacing your own integration with an official package later changes
  `jadpo.lock`, the folder and the `use` lines, and not the code that
  calls it.
- **Publishing moves code out of the app.** A package other apps depend on
  gets its own repository and versions. Every app installs it into
  `packages/`, the one it started in included.

### Two versions side by side

Two versions of one package can be held at once: a provider during an
upgrade, a candidate version while the upgrade plan compiles the app
against it, or two library versions while callers move across. Each is
its own package in its own folder, both installed or both the app's own.
While two are held, every name written through either carries its
version, such as `Postcodes.v3.UkPostcode`. One `use` line brings in both,
because it names the package's folder.

Here the app's own `Postcodes` is held at `v2` and `v3` while callers move
across:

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

A name without its version while two are held is
`package.version_needed`. Once the old version goes, a name that still
carries the version is `package.version_unneeded`, whose suggested edit
drops it. Both are listed under "Package errors".

While two versions of a library package that carries translations are
held, the app words each under a key that carries the version,
`postcodes_v3: { }`, as its names do
([Jadpo's and packages' text](10-configuration-and-time.md#jadpos-and-packages-text)).

### Names

- **Some provider brand names are reserved.** `Stripe`, `Twilio` and `GitHub`
  are kept for official packages, none of which exists yet. An app's own
  integration can't take one (`package.reserved_name`), so `Stripe` in code
  can only ever mean the official package. Name yours something else, such as
  `StripeApi.v1`.
- **Two packages never share a name in code.** Installing a registry package
  whose name one of the app's own integrations or libraries already uses
  stops and asks for the app's own to be renamed first, with
  [`jadpo rename`](14-tooling.md#jadpo-rename).
- **A package's name can't clash with any other name.** Domain, library
  and standard-library names are unique among themselves, and a package's
  name joins them. Installing a package refuses one whose name the app
  already uses for a domain, a library or any declaration.
- **Registry names are scoped by publisher**: a package's identity in the
  registry is `@publisher/name`, such as `@acme/postcodes`, and Jadpo's
  official packages are `@jadpo/…`. In code a package keeps its own name
  and version label (`Postcodes.v2`), so two publishers' packages with one
  code name can't be installed in the same app. `jadpo package add` takes
  the scoped name, and the lock's `registry` source records it
  ([The registry protocol](#the-registry-protocol)).
- A package is named in UpperCamelCase with its own version label, such
  as `Stripe.v2024_06_20` or `Postcodes.v2`. Its folder is the name in
  lower_snake_case with the version below it.

## Where packages come from
<!-- topic: where-packages-come-from -->

A package reaches your app in one of five ways. The first three install it in
`packages/`, and the last two make it your app's own, in `shared/providers/`:

| Where it comes from | What you do | Use it for |
|---|---|---|
| The registry at jadpo.dev | `jadpo package add @jadpo/resend` | A public package, such as [one of Jadpo's own](#jadpos-own-packages) ([The registry](#the-registry)) |
| A folder | `jadpo package add ../postcodes` | A package you have on your machine |
| A git tag | `jadpo package add github.com/acme/postcodes@v2.1.0` | A package in a repository of its own, with `package.jadpo` at the repository's root ([Private packages come from git](#private-packages-come-from-git)) |
| An OpenAPI document | `jadpo package import openapi orders.json --as Orders.v1` | An API that publishes one ([An importer](#an-importer)) |
| By hand | Write the files in `shared/providers/<name>/<version>/` | An API that publishes only HTML docs ([Written by hand](#written-by-hand-when-there-is-no-specification)) |

The registry, a folder or a tag is read once, when the package is added or
updated. The package is then pinned in `jadpo.lock` with its source and digest,
and your app holds its own copy to commit.

A name starting `@` is the registry's: `@jadpo/resend` is the package `resend`
published by `@jadpo`. A name with no publisher, such as `jadpo package add
resend`, means Jadpo's own, `@jadpo/resend`. A name the registry doesn't have
is [`install.not_in_registry`](../errors/install.not_in_registry.md), and
nothing is installed.

### Jadpo's own packages

Jadpo publishes four packages of its own: `Resend.v1`, which sends your
app's email, `OpenAi.v1` and `Anthropic.v1`, which answer your app's
[model calls](21-ai.md), and `AmazonSqs.v2012_11_05`, which receives from a
queue. Jadpo has no package for Stripe, Twilio, GitHub or any other provider, so
for those use the importer or write your own.

They are on the registry as `@jadpo/resend`, `@jadpo/open-ai`,
`@jadpo/anthropic` and `@jadpo/amazon-sqs`, each published from its own
repository under [jadpo-dev](https://github.com/jadpo-dev). This adds Resend's,
run in your project's folder:

```sh
jadpo package add @jadpo/resend
```

[Use a package from the registry](../guides/22-use-a-package-from-the-registry.md)
shows what it prints: the publisher, `@jadpo, official`, the package's age and
its facts.

A package from the registry carries its verified publisher, so it needs no
acceptance of
`PackageChange.git_source`, as one installed from a git repository does
([Installing safely](#installing-safely)). `jadpo check` and `jadpo build` read
only your app's copy, in `packages/resend/v1/`, and never go online.

Resend's package has no fixed host, so its connection gives one as well as its
key, each from a setting:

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

The registry at jadpo.dev holds public Jadpo packages of both kinds, as Jadpo
source with no native code and no install script. Find one with `jadpo package
search <words>`, or on [jadpo.dev/packages](https://jadpo.dev/packages). Nothing in a package runs when it is installed, and its code runs only
when started ([What package code may do](#what-package-code-may-do)). A
malicious package could still name the wrong host or mark an unsafe call
idempotent, so hosts, services and every package change appear in the approval
report, the summary a person signs off before a release. How it works is in
[The public registry](#the-public-registry).

### An importer

`jadpo package import <format> <file>` turns a published description into
the app's own integration once, offline, in
`shared/providers/<name>/<version>/`:

| Format | Typical source | What it gives |
|---|---|---|
| `openapi` | Most REST APIs (Stripe, Twilio, GitHub), and every Jadpo API | Operations, types, error responses; from a Jadpo app, exact (its `x-jadpo` fields) |
| `smithy` | AWS, one model per service | The same, plus AWS's protocols and signing |
| `postman` | A provider's published Postman collection | Operations and example bodies; types inferred from examples |
| `har` | A browser or proxy capture of real traffic | Operations and real responses; values stripped, shapes kept |
| `dts` | The provider's official TypeScript SDK (`.d.ts` files) | Exact types and SDK method names; no HTTP method or path, so the agent adds those from the docs |

Only `openapi` works today. The others stop with `toolchain.not_built_yet`.

`openapi` reads a local file: `jadpo package import openapi
../orders/build/openapi/main.json`, with `--as Orders.v1` to name the
package. "How the OpenAPI importer reads a document", further down this
page, says how it reads one.

An agent then fills in what the source leaves out: which calls change
something, idempotency, error names, and decoding (OpenAPI often says only
`integer` for Unix seconds). A person reviews that diff. Corrections to a
wrong specification live in the package and survive the next import,
because the importer merges rather than overwrites, as an
[OpenAPI Overlay](https://spec.openapis.org/overlay/v1.0.0) does.

### Written by hand, when there is no specification

Many APIs publish only HTML docs. A package is Jadpo source, so for these
an agent writes the package files directly from the docs, in exactly the
format an importer produces. Nothing else changes: the same compiler
checks, the same fakes, the same review. A package needs only the
operations the app uses, so it can start with one operation and grow.

Its reviewed types are listed in `provider { }`'s own `reviewed:`.

### Mapping imported types to standard types

An imported description says little about what a field *is*: OpenAPI's
`integer` may be pence, Unix seconds or a count. A package's public types
use the standard types, such as `Money` and `Instant`, where one fits
(`type.standard_exists`, [Standard library](19-standard-library.md)). So
an import maps fields to them in six layers, and nothing is guessed
silently:

1. **Exact mappings.** A description's own format hints map without
   judgement: OpenAPI's `date-time` to `Instant`, `date` to `CalendarDate`,
   `email` to `Email`, `uri` to `Url`, `uuid` to `Uuid`, `ipv4` and `ipv6` to
   `IpAddress`, ISO 4217 and ISO 3166 enumerations to `Currency` and
   `Country`.
2. **Shape and name detection,** with the same matcher as
   `type.standard_exists`: `amount` with a sibling `currency` to `Money`,
   `lat`/`lng` to `Point`, an integer named like a time (`created`,
   `*_at`) as a candidate `Instant` from seconds. The provider's own shape
   becomes a named decoding at the edge (Stripe's `amount: 1050, currency:
   "gbp"` decodes to `Money`, with a field's `wire_parts:` under
   "Decoding"), so the app only ever sees the standard type.
3. **Findings on what was flagged.** Every candidate the importer is not
   certain of is a declinable error on that field,
   `package.standard_candidate`, whose `next:` says what
   to check, marked `(agent)`: confirm against the docs and swap, or decline
   with a reason that `jadpo approval` shows.
4. **One scoped review of the whole package.** The import ends with one
   broad instruction to the agent: go through every imported type the app
   reaches against the provider's documentation, use the standard type
   wherever one fits, add a decoding wherever a format is undocumented
   (seconds, cents, comma-separated lists), and mark which operations change
   something and which are idempotent. The review covers the operations the
   app calls and every type they reach, never the whole description
   (Stripe's has 1,180 types), and grows when the app calls something new.
   Each imported type starts unreviewed; the agent marks it reviewed when it
   has gone through it; `jadpo check` lists reviewed and outstanding types
   for the operations the app calls, and `jadpo approval` shows a person
   any type shipped unreviewed. Publishing needs every public type reviewed.
5. **Confirmation by real responses.** An operation the app calls stays
   unconfirmed until `jadpo package record` has checked a sandbox response
   against it ("Provenance and confirmation", below).
6. **The safety net.** The package is Jadpo source, so
   `type.standard_exists` runs on it as on any code: a field that looks like
   a standard type and was not mapped blocks `check` until it is swapped or
   declined.

The import's own output lists what it mapped, the findings, the scoped
review instruction and the operations still unconfirmed, with `--json` for
agents. Corrections made in review survive the next import, because the
importer merges rather than overwrites.

> The agent marks a type reviewed by listing it in
> `provider.jadpo`'s `imported:`, `reviewed: [Charge, Shop]`, each one of
> the package's own types, once (`package.provider_invalid`). The review's
> scope is worked out from the calls on every check, so it grows when the
> app calls something new: the package's types each operation the app
> calls takes and gives reach, through fields, list items, payload
> variants and refinements. `jadpo check`, once it passes, lists the types
> still to review and the calls no recording confirms, counts both in its
> footer, and gives every call and type in `--json` as `providers`;
> neither stops it. With nothing left a passing check is one line; with
> something left it reads:
>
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
> It writes the same to `build/report/providers.md` and `.json`, for
> `jadpo approval` to show a person what ships unreviewed or unconfirmed.
> The import ends with the scoped instruction: the types
> the app's calls reach still to review, or, while it calls none of the
> package's operations, when the review starts; and the calls not yet
> confirmed. Importing again keeps `reviewed:`, less any type the
> description added to, which the summary lists under "To review again".
> The choices are in "The scoped review and unconfirmed operations"
> below.

### Provenance and confirmation

Every operation says where it came from, so a reviewer knows how far to
trust it:

| `source:` | Meaning | Also records |
|---|---|---|
| `PackageSource.imported` | From a published description (OpenAPI, Smithy, Postman, `.d.ts`, GraphQL introspection later) | `provider.jadpo`'s `imported:` names the file and its digest |
| `PackageSource.written` | Written from the provider's docs | `docs:` with the page's URL |

An operation is **confirmed** when a real response has been checked against
it. `jadpo package record <connection> <operation>` calls the provider's
sandbox once, then checks the operation's output type against the response,
or writes the type if there is none yet. It saves the response, with values
replaced by placeholders, as `recordings/<resource>.<operation>.json` in the
package; every decoder must decode every recorded response, on every build
of the app's own integration and at publish. An operation imported from a
HAR capture is confirmed from the start. `record` refuses a connection whose
environment is live.

Written operations that are not confirmed are allowed in every build. The
approval report flags them, and CI requires a passing contract run against
the sandbox for each one (see "Tests and fakes").

> `jadpo package record <connection>
> <resource>.<operation>` calls the sandbox once through the connection,
> with its credential from `.env.local` and the operation's input, written
> as a route's body is, from `--input`. It checks the answer against the
> operation's output type and keeps it as the recording: along
> `output_at:`, only the members the type declares, each plain text or
> number replaced by a placeholder naming its built-in type (`"{Text}"`),
> and what the package's own encodings and decoders read kept as sent.
> The surface then marks the operation `confirmed`, and `jadpo test`
> decodes the recording ("Recording errors"):
>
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
> It refuses before anything is sent a connection whose environment is
> live, or whose credential nothing sets (`recording.refused`), and keeps
> nothing from an answer that doesn't decode or a refusal
> (`recording.failed`):
>
> ```text
> $ jadpo package record couriers bookings.create --input '{"postcode": "N1 9GU"}'
> error: The sandbox's answer to `couriers.bookings.create` doesn't decode as `Booking`
>   reason: Reading it found `variant` on `status`: the operation's types and the provider disagree, so a real call would fault. Nothing was recorded.
>   next: Correct `Booking` against the answer and the provider's documentation, then run it again (agent)
>   rule: recording.failed
>   help: https://jadpo.dev/docs/errors/recording.failed
> ```
>
> An operation with no `output:` has its type written from the answer
> first, then the answer is recorded through it. The choices are in
> "Recordings" below.

### Installing safely

- **Every package is verified at install, wherever it came from**:
  `jadpo package add` and `update` regenerate the surface from the
  package's code and refuse one that differs from its committed
  `surface.jadpo_record`.
- **The lock** records each package's version, digest and source:
  `registry`, `git` (the repository, the tag and the tag's commit), `path`
  (a folder, relative to your project), `app` (another Jadpo app's
  folder or address, [Packages from other Jadpo apps](#packages-from-other-jadpo-apps))
  or `link`
  (a live checkout during development, below). A public package can never
  stand in for a git one. `jadpo check` and `jadpo build` read the lock and
  the committed folders only.
- **Publisher trust.** A third party's package from git, rather than the
  registry, is unverified, and needs a person's acceptance in the change
  that installs it: `AcmeCouriers.v1: PackageChange.git_source`
  ([Acceptances](18-records-and-manifest.md#acceptances)). Registry
  packages carry their verified publisher, and curated ones are marked
  official.
- **Your own company's repositories** are listed in `application { }`'s
  `packages:` section, each a host and path ending in `/`:

  ```text
  packages: {
      own_sources: ["github.com/acme/", "git.acme.example/platform/"]
  }
  ```

  A package locked from a repository under one of them needs no
  `PackageChange.git_source`; everything else about it is reviewed as for
  any package. Adding an entry, or widening one, is a decision:
  `"github.com/acme/": PolicyChange.own_source_added`, so an agent can't
  let a stranger's repository in. Removing one needs nothing, nor does
  narrowing one, or adding one below an entry already there, since no new
  repository gets in. The list is kept in `access.jadpo_record` as
  `own_source` lines, which gives the check its before side.

  A repository is under an entry by its host and its whole path parts,
  never by how its text starts, and an address that can't be told apart
  from someone else's is under nothing, which only costs a person's
  acceptance:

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

  An entry itself is refused unless it is a lower-case host and a path
  ending in `/`, `package.own_source_invalid`: `github.com/` alone would
  let in every repository on the host.
- **Prose is unverified wherever it comes from**, such as `///`
  descriptions and `GUIDE.md`. Nothing safety-relevant relies on it.

> `jadpo package add` from a folder (`../postcodes`)
> or from a git repository at a release tag
> (`github.com/acme/postcodes@v2.1.0`): the package is compiled as the
> app's own integration would be, the surface its code gives has to be its
> committed `surface.jadpo_record` byte for byte (`install.surface_mismatch`),
> and only then is it copied into `packages/<name>/<version>/` and locked
> with its version, digest and source. `update` moves one to its newest
> release and shows what changed for review
> ([Review and records](18-records-and-manifest.md)). `remove` takes out
> one the app no longer uses (`install.in_use`), and `link` and `unlink`
> are under [Developing and publishing a package](#developing-and-publishing-a-package).
> The choices are in "How packages are installed and linked" below.
>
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
>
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

Not built yet: importers other than `openapi`, and a HAR capture's
operations.

`jadpo package add <name>` is designed to look in a fixed order and record which
step it used, so an agent never improvises where to look: the registry, the
official package first; the provider's published specification, given a URL or
found in its known places; an importer, from the official SDK's type definitions,
a Postman collection or a HAR capture; then written from the provider's
documentation by an agent. Today a name asks only the registry. For a provider
the registry doesn't have, use `jadpo package import openapi` or write the
package by hand, as the table at the top of this topic shows.

## A package's surface
<!-- topic: the-surface -->

A package's surface is everything it offers an app, in one file you can
read. To see a package's surface, run `jadpo package show <name>`. The
compiler works it out from the package's code and writes it to
`surface.jadpo_record`, beside `package.jadpo`. It lists:

- the package's description, licence and version;
- every public type with its fields and constraints, and every failure
  with its kind and code;
- every public library's functions, with their signatures, failures and
  descriptions;
- every recipe;
- for a provider: its operations (wire and output types both); each
  public action with the operations it calls on each path, which of them
  change something and which failures can follow an effect; its hosts or
  container, credential scheme, settings and polls; and the capabilities
  it provides.

### Read as a diff

The surface is plain text in the format of
[the public API record](07-http.md#the-public-api-record), not JSON. Like
every `.jadpo_record` file, it starts with a line saying what wrote it
([Review and records](18-records-and-manifest.md)). Installed packages
are committed, so every upgrade's pull request carries the surface diff,
and a reviewer reads "removed `bookings.cancel`, new failure
`PostcodeNotServed`" in plain text.

Every entry points at its file, such as `types/booking.jadpo`, so an agent
reads the surface first and opens only what it needs. A file is named
after what it declares, so the pointer never goes stale.

### Generated, never written by hand

`jadpo package check` writes the surface. `add`, `update` and the registry
refuse a surface that doesn't match the code. The surface of an app's own
integration is generated into `build/`.

The surface is kept out of `package.jadpo`, which a person writes. The
descriptions stay in the source as `///` comments, where the author edits
them.

### `jadpo package show`

`jadpo package show <name>` prints the description, licence, version,
kind and public surface. `jadpo package show <name> <declaration>` prints
one operation, type or function with its description and file. `--guide`
prints `GUIDE.md`, and `--json` gives tools and agents the same. It works
for installed packages and the app's own integrations alike.

### It decides the version

Publishing compares the new surface with the last release's, and refuses
a breaking change without a new major version. A breaking change is a
public name removed, a field retyped or a new failure. The upgrade plan
diffs the same two files.

> The surface is `surface.jadpo_record` (`record
> surface 1`): the package's entry (description, file, kind, version,
> licence, Jadpo version, guide), a provider's `provider` entry (protocol,
> hosts or container, credential scheme, idempotency key), each public
> resource's operations, each public library's functions, each public
> type and failure, and each recipe, every entry with its file. `jadpo
> package show` prints it, one declaration in full or the guide, for
> installed packages and the app's own integrations alike, and `jadpo
> check` writes each own integration's surface to
> `build/providers/<name>/<version>/surface.jadpo_record`. The
> `postcodes` library package's, as `jadpo package check` writes it:
>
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
>
> and `jadpo package show` in an app that installed it:
>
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
>
> `add` and `update` verify the surface at install (under "Installing
> safely"); the choices are in "How the surface and the publishing bar
> work" below.

## Developing and publishing a package
<!-- topic: developing-and-publishing-a-package -->

[Publish a package](../guides/23-publish-a-package.md) does the whole job, start to finish.

A package lives in its own repository. To start one, run
`jadpo package new <Name> --library` or `--provider`. It writes the
package format, plus `recipes/`, a `sample/` app that the recipes and
tests run against, and `GUIDE.md`, with a small example of each to replace
([`jadpo package new`](14-tooling.md#jadpo-package-new)). It passes `jadpo
package check` as written. Its licence is `Licence.proprietary` until you
choose another, and its publisher is whoever you name with `--publisher`.

### Developing it

- `jadpo test` runs the package's tests, the examples in its
  descriptions, its decoders against its recordings, and its recipes
  compiled into `sample/`.
- `jadpo package record` and `conform` work against the provider's
  sandbox.
- `jadpo package check` runs the whole publishing bar locally, writes
  `surface.jadpo_record`, and compares it with the surface at the previous
  tag.

### Trying it in an app before publishing

`jadpo package link ../acme-pricing` compiles the app against the live
checkout and records the link in the lock. `jadpo build` for production,
and CI, refuse a link, so it can never ship. `jadpo package unlink`
restores the installed version.

### Private packages come from git

`jadpo package add github.com/acme/acme-pricing@v2.1.0` installs a
private package. A version is a git tag, which the package's CI adds only
after `jadpo package check` passes. Access is the developer's or CI's own
git access. There is no `jadpo login` and no private registry: packages
are committed into apps, so a registry's caching would add nothing.

### Public packages

Public packages go to the registry from a tag in a public git repository
([Releasing](#releasing)). Before the first release, sign in on jadpo.dev,
choose your publisher name, the `@name` your packages are published under, and
add the user or organisation that holds your repositories on GitHub or another
git host, then add a passkey. Each release is then:

1. `jadpo package check`, then commit what it writes.
2. `git tag v<version>` and `git push origin v<version>`.
3. `jadpo package publish`, which asks the registry to fetch, build and test
   that tag, and waits for the answer.
4. On your account page on jadpo.dev, the version is listed under "Ready to
   publish". Open it and publish it with your passkey. Anyone can install it
   from then on.

[Publish a package](../guides/23-publish-a-package.md) goes through it from an
empty folder.

> `jadpo package link <folder>` writes `package
> Postcodes.v2 link ../postcodes` in the lock and keeps the line it
> replaced in `.jadpo/links`; from then on every `jadpo check`, `test` and
> `dev` reads the checkout's files in place of `packages/postcodes/v2/`,
> which stays as installed, and shows its problems at the checkout's paths.
> With `CI` set, `jadpo check` and `jadpo test` refuse the link
> (`install.link_refused`), and `jadpo build` will always. `jadpo package
> unlink postcodes` puts the installed line back:
>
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

### What publishing requires

`jadpo package publish`, and `jadpo package check` before a tag, refuse a
package unless:

1. it compiles with no errors and no warnings;
2. every public type, failure, library and library function has a `///`
   description;
3. every function of a public library has at least one example in its
   description,
   compiled and run at publish, and every failure it can raise is shown by
   an example or a test;
4. its tests pass, every decoder decodes every recorded response, a
   field's decode and encode pair round-trips, and every recipe compiles
   and passes its tests in `sample/`;
5. its version agrees with the surface diff;
6. its changelog's list of changes is generated from the surface diff, and
   the author writes only why;
7. it declares a licence from the fixed list (not `.proprietary`, for the
   public registry) and the lowest Jadpo version it needs;
8. it names its publisher;
9. for a provider package, an agent has reviewed every public type against
   the provider's documentation.

The bar applies only to what is published: the app's own integrations and
libraries skip it. Examples are part of the bar because they must run,
which the compiler can check. An operation that takes a `Password` passes it,
and shows in the surface: the app that calls it answers for that
([Sending a password to a provider](19-standard-library.md#sending-a-password-to-a-provider)).

A library package also ships complete wording in its own default locale,
with a `///` description on every public message
([Packages' text in an app](10-configuration-and-time.md#packages-text-in-an-app)). The bar's
`wording` row, shown when the package carries translations, holds every
language the package ships to completeness, and item 2 asks for the
description of every public message.

> `jadpo package check`, run in a package's own
> repository, checks the package placed as the app's own integration in a
> scratch app (the golden rule) and shows each problem at its place in the
> package's folder. Item 1 is the check itself, `type.standard_exists` on
> the package's public types among it
> ([Standard library](19-standard-library.md)), and for a provider
> `package.standard_candidate` on its public objects; item 2 is
> `publish.description_missing`; item 9 is the `reviewed` row, after
> `described`, and each public type missing from `reviewed:` is
> `publish.type_unreviewed` (under "The scoped review and unconfirmed
> operations"); item 4's tests are the package's own
> `.test.jadpo` files; item 5 works out the version from the surface at
> the last tag (or the release `--previous` names) and refuses a breaking
> change (`publish.breaking_change`);
> item 7 is the index's own check and the `licence` row: `check` passes
> `Licence.proprietary`, because a private package's CI runs it before a tag, and
> `verify` and `publish` refuse it (`publish.licence_proprietary`). Item 8 is the
> `publisher` row: `check` says
> `left out` and passes, because a private package's CI runs it before a tag,
> and `verify` and `publish` refuse the package
> (`publish.publisher_missing`). Item 4's decoders are the `decoders`
> row, every decoder over every recording with each field's `decode:` and
> `encode:` round-tripping ("Recording errors"), and its recipes the
> `recipes` row (under "Recipes"). The surface is written whenever the
> package compiles and its version is allowed.
>
> Item 3: each ```` ```jadpo ```` block in a
> public declaration's `///` description runs as a test of the package,
> a function of a public library without one is
> `publish.example_missing`, as is a failure it can raise that no example
> or test asserts with `fails`, and an example that doesn't compile or hold
> is `publish.example_failed` at its line in the description. Item 6: the
> new version's section of `CHANGELOG.md` is written from the surface's
> changes, and a release whose section says nothing beneath the list is
> `publish.changelog_missing`:
>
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
> An example is a test's body in the description; the changelog's list is
> the first list under its version, and the author writes why beneath it:
>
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
>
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

The registry at jadpo.dev holds public Jadpo packages of both kinds. It is a
Jadpo application, deployed to Cloudflare Workers, and calls one
service that isn't Jadpo code: the verifier, the `jadpo` tool in a
container, which compiles and checks what is published.

Four things the language already does make most attacks on package
registries impossible here: nothing in a package runs at install or build,
packages have no dependencies, an app commits the exact source it runs, and
every host a package reaches is declared. The rules below cover what is
left: a hijacked or hostile publisher releasing code that returns wrong
values or sends data to a host it may already reach.

### Names and publishers

- **A package's registry name is `@publisher/name`**, such as
  `@acme/postcodes`; Jadpo's official packages are `@jadpo/…`. In code it
  keeps its own name and version label (`Postcodes.v2`), and the registry's
  own part comes from that: `AcmeCouriers` under `@acme` is
  `@acme/acme-couriers`.
- **`package.jadpo` names its publisher**, so a fork can't be published as
  the original. A release goes under the publisher it names, and only their
  releasers can confirm it; a fork names its own handle and is its own package.
  A package only used by path or from git may leave the key out, and the
  publishing bar refuses one with none.
- **A name is never reused**, after a yank, a takedown or a publisher
  leaving. A name close to a popular one under another publisher, or to a
  reserved brand, needs Jadpo's approval.
- **A provider's own package is marked so.** A publisher may prove it
  holds a domain, with a DNS record the registry checks. A provider
  package whose every host is under a domain its publisher proved, such
  as `@stripe/stripe` reaching only `api.stripe.com`, is marked as the
  provider's own: `jadpo package add`, `show` and `search` print it beside
  the publisher, and the registry's answer for the package says so. A
  reserved brand name, such as `Stripe`, goes only to a publisher who
  proved the brand's domain, or to `@jadpo`. The provider publishes from
  its own repository like anyone, and the registry serves the archive its
  verifier checked, by digest, as it serves every release, so an app
  installs it from the registry and needs no acceptance for a package
  from git. `official` stays the mark of Jadpo's own `@jadpo/…` packages.
- **A publisher is a person or an organisation.** An organisation's owners
  manage its members and packages; its releasers confirm releases; other
  members see pending releases. An organisation with two owners needs both
  owners' passkeys to change its owners.
- **Accounts sign in by magic link or passkey**, and later with Google or
  GitHub. Anything that publishes, confirms, cancels, yanks, marks a
  release urgent or changes members needs a passkey; an email address
  alone never grants it. Each person can keep several passkeys.
- **A package with one releaser says so** on its page.

### Releasing

A release is made from a tag in any public git repository reached over
HTTPS. The registry never accepts an upload, and no publish token exists.

1. `jadpo package publish` (or the jadpo.dev page) asks the registry to
   publish a repository at a tag, naming its publisher too, and needs no
   sign-in, because nothing goes live without a releaser.
2. The verifier resolves the tag to its commit, fetches that commit, and
   then, with no network, checks it: only Jadpo source and the package's
   text files (`package.jadpo`, `provider.jadpo`, `GUIDE.md`,
   `CHANGELOG.md`, recordings and translations), within the size limit,
   and the whole publishing bar. Everything the registry shows about the
   release is worked out from that source, never from anything the
   publisher sends.
3. **Once checked, a releaser publishes it with a passkey**, on its page
   showing its version, surface diff, changelog and facts.
4. It goes live, its digest is added to the public log, and its pages are
   written.

- **A release is refused when it isn't its publisher's to make**
  ([`publish.publisher_mismatch`](../errors/publish.publisher_mismatch.md)).
  The registry reads the publisher from the release's facts, and fails it with
  the bar's `publisher` row when the repository's earlier releases are another
  publisher's, or when the name it would take is released from another
  repository, as a fork still naming the original is. When it knows who the
  release is for (a repository it holds, or the publisher a signed-in member
  asks as on jadpo.dev) it also tells the verifier, which fails the release
  itself when `package.jadpo` names anyone else. A new name from a new
  repository has no one to compare with: it waits for a releaser of the
  publisher it names, which a stranger can't be. An owner moves a package to
  another repository on its page, with a passkey.
- **Routine releases may release themselves.** A package can opt into
  automatic release 24 hours after a release goes pending, unless a member
  cancels it; every member is told when it goes pending. Only a release
  that isn't a new major and adds no host, no new place personal data is
  sent and no new call that changes something qualifies. Any other release
  always needs the passkey.
- **Any releaser can confirm**, with their own passkey.
- **A new releaser waits seven days** before they can confirm a release,
  and every member is told they were added. Removing a releaser takes
  effect at once.
- **A tag that moves is refused.** A tag that later points at another
  commit is reported to the publisher, and the registry keeps the source
  of the commit that was confirmed.
- **Succession is named in advance.** An owner may name a successor, who
  can claim the package once the owner hasn't signed in for six months,
  after the owner is emailed and has 30 days to refuse. A package moving to
  another publisher is shown in every app's next update and restarts the
  three-day wait below. Without a named successor Jadpo never hands a
  package to anyone: it can be marked unmaintained, and a fork is
  published under its own name.

### What a release shows

The verifier works out a release's **facts** from the compiled graph:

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

- **Facts and checks, never one score.** Each line is a fact or a check that
  passes or fails. Downloads and stars aren't shown in ranking, and there
  are no ratings or reviews.
- **A written account of the package**, by a model, from its source,
  descriptions and examples: what it is for, and each public function in
  plain words with the ideas it involves. It is labelled as written by a
  model, and is checked against the surface and the facts: an account that
  names a declaration the package doesn't have, or an effect the facts
  don't show, is written again. A model also reads each release's source
  diff for what the facts can't show, such as a new literal that looks
  like an account number, and flags it to Jadpo; it never decides
  anything.
- **The same facts everywhere**: `jadpo package check` prints them while
  the package is written, and the pending release, the package's page,
  `jadpo package show` and `--json` show the same ones.
- **Reports, not reviews.** A security report goes privately to the
  publisher and Jadpo; suspected malware goes to Jadpo. An app may opt in
  to telling the registry when its scheduled contract run gets a
  response a package can no longer decode, sending the shape that failed
  and never the values ([`POST decode-failures`](#the-registry-protocol)),
  with `report_decode_failures: true` in `application { }`'s `packages:`
  ([Reporting what a package can't decode](#reporting-what-a-package-cant-decode)).
  Issues stay in the package's repository.

### The changelog

`CHANGELOG.md` is written from the release's **change record**. Each entry
names a declaration and what happened to it: added, removed, retyped, a new
failure, a new host, personal data sent somewhere new, a field's label moved
from a category to `personal: none`, or its behaviour changed. The author
writes only why.

- **Behaviour the types don't show.** The verifier runs the previous
  release's examples and tests against the new code. Each one that now
  fails is a "behaviour changed" entry. A minor or patch release with one
  is refused unless the author marks it a fix and says why, with a line
  under the new version's list: ``Fix `uk.parse`: why it had to change``.

### Search

People and agents describe what they need in words, usually without
knowing its types, so search reads text first.

- **What is searched**: each package's written account, its descriptions
  and examples, and each public function's own account, by words (for
  exact terms such as "H3") and by meaning (embeddings, with `ai.embed`
  and a `Vector` field, [AI](21-ai.md)). A result names the function that
  answers the query.
- **The standard library is in the same index and comes first**, so an
  agent asking for what Jadpo has built in is told so.
- **Shape, when the asker knows it.** Each public function also has a
  fingerprint of its structure: inputs and outputs reduced to standard
  types and their constraints, its failures and its effects. `--from` and
  `--to` filter by it, reading the shapes from the app; the tool sends
  shapes, never source.
- Results are ranked by fit, then by the facts.

### Installing and updating from the registry

The rules in [Installing safely](#installing-safely) all apply.

- **`jadpo package add @acme/postcodes` installs that exact name or
  stops.** It never picks a near match, and it shows the publisher,
  whether they are verified, the package's age and its facts. It takes the
  newest release that isn't yanked or a pre-release, at once, or the one
  `--to` names. A bare `jadpo package add postcodes` means Jadpo's own,
  `@jadpo/postcodes`, or nothing (`install.not_in_registry`).
- **Every digest is checked against the public log**, so the registry
  can't give one app different code from another.
- **Releases are available as soon as they are live.** `jadpo package
  update <name>` with no version takes the newest release of its major
  version at least three days old, and names the newer ones it skipped.
  `--to <version>` takes that release at once, after showing its facts.
  The wait is the client's, so CI and a laptop agree on it.
- **Urgent releases skip the wait.** A releaser marks a release urgent, with
  a reason and a passkey, even under automatic release. The registry
  publishes an advisory against the versions it fixes, and `update` takes
  it at once and says why. The urgent mark is shown on the release. Under a
  new publisher an urgent mark doesn't skip the wait, since a mark that
  publisher made can't be what lets its first release through.
- **Before an update** the review ([Package upgrades](18-records-and-manifest.md#package-upgrades))
  also shows a new publisher or owner since the installed version, and the
  change record. A package handed to another publisher goes on under its
  own name there (`successor` in the protocol), and `update` follows it:
  each of its releases has its own time, so the three days start again, and
  the lock's `registry` line moves to the new name.
- **An app can always fix a package itself**: an installed package is in
  the format of the app's own integrations, so it can be copied into
  `shared/providers/` and changed there.

### Yanks, takedowns and advisories

- **A release is never changed or deleted by its publisher.** A releaser
  may yank one: new installs refuse it, and apps that have it keep
  working. Jadpo removes a release only for malware or a legal order,
  leaving a record of why.
- **An advisory names declarations and versions** (`Postcodes.uk.parse`,
  2.0.0 to 2.1.2), not just a package. `jadpo package audit` lists the
  advisories against the app's packages and says whether the app reaches
  each affected declaration. It is the one check that goes online; `jadpo
  check` and `build` never do. Run it in CI: an advisory the app reaches
  fails it (`package.advisory`), and one it doesn't is only listed.
- **Copies are tracked.** Packages copy code instead of depending on each
  other, so the verifier fingerprints every public declaration's
  normalised source. An advisory also names the packages carrying a copy,
  and their publishers are told.

### Compatibility with Jadpo releases

Every package is compiled and tested against each Jadpo pre-release, so a
release that would break the ecosystem is caught before and when it ships. A package's page lists the Jadpo releases it works with,
with nothing for its author to do. The lowest Jadpo version its
`package.jadpo` declares is checked against that list. When a release
breaks a package, its publisher is told the errors and what `jadpo fix`
would change.

### Developing for the registry

- `jadpo package check` prints the facts, the version the surface diff
  gives and the change record, exactly as the registry will show them.
- `jadpo package preview` serves the package's registry page locally.
- `jadpo package publish --dry-run` runs the verifier on the pushed tag's
  commit and publishes nothing. Like `publish`, it first holds the package
  to the bar here, and needs the checkout to be the tag's commit, unchanged,
  with the same tag on `origin` (`publish.not_at_tag`), so the bar runs on
  what the registry will fetch.
- The verifier checks with the Jadpo release the package declares and the
  newest, so a local pass with either is a pass at the registry.

### Not built yet

The registry at jadpo.dev does what this topic describes, apart from these:
compatibility runs against Jadpo's pre-releases, telling a publisher what
`jadpo fix` would change, signing its log's heads, keeping and showing
the reports an app's contract runs send, and a publisher proving a domain,
with the mark of a provider's own package. Accounts are open to a short list of people for now; anyone can search
and install.

## The registry protocol
<!-- topic: the-registry-protocol -->

The protocol is what the `jadpo` tool and the registry application are each
built against. It is served at `https://jadpo.dev/registry/v1/` as JSON,
with failures in the [failure envelope](07-http.md), and is versioned by
its path. Reads need no sign-in. The `jadpo` tool never signs in: nothing
it can send makes a release live.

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

- **The log** is an append-only Merkle tree of releases, hashed as RFC
  6962 does with SHA-256. Each leaf is one line, `@acme/postcodes 2.1.0
  sha256:…`, so a logged digest can't stand for another package's or
  version's release. `add` and `update` keep the last head they saw in
  `.jadpo/registry_head`, ask `log/consistency` from its size to the new
  head's and refuse a head the proof doesn't show extends it, then ask
  `log/proof` at the new head's size and refuse a release it doesn't show
  is in the log. Proofs are made by RFC 6962's definitions and checked by
  RFC 9162's algorithms; the root is never sent with a proof, since a
  client checks it against the head it holds.
- **A head can be signed.** `GET log/signed-head`'s `signature` is an Ed25519
  signature over the one line `jadpo-log-head {size} {root}`, its root as 64
  hex digits, written as a `Bytes` is, and its `key` the `PublicKey` it
  verifies against. A registry keeps its signing keys as data and signs with
  [`crypto.sign`](19-standard-library.md#signatures), so it can change them.
  `jadpo` holds the public registry's keys; when it holds any for the registry
  it asks, it asks for this row instead of `log/head` and refuses a head with
  no signature, a signature that isn't its key's, or a key it doesn't hold
  (`install.not_proved`). `JADPO_REGISTRY_KEY` gives a stand-in's keys,
  comma-separated.
- **A placeholder fills a whole segment**, so `{publisher}` is the handle
  with its `@`: `GET packages/@acme/postcodes` is `packages/{publisher}/{name}`
  with `publisher` `@acme`. Each part of a scoped name is lower-case
  letters and digits, starting with a letter, with single `-`s between
  them, at most 39 characters.
- **Every answer's field is always sent**, `null` where it has no value,
  as a Jadpo application writes an output; sizes and indexes are JSON
  numbers. A release's facts are the table in [What a release
  shows](#what-a-release-shows), less the Jadpo releases it works with,
  which are the release's own field since they grow after it is checked.
  `publisher` is the handle `package.jadpo` names, `null` where it names none,
  which only a release that failed can have.
  A change record's entry is its `declaration`, its `kind` (`function`,
  `type`, `provider`), `change` (`added`, `removed`, `retyped`,
  `new_failure`, `new_host`, `personal_data_sent`, `marked_not_personal`,
  `behaviour_changed`),
  `detail` and `why`.
- **A release refused for its publisher** is `failed` with a bar row whose
  `check` is `publisher` and whose `detail` says why, which `jadpo package
  publish` shows as `publish.publisher_mismatch`. An optional `publisher`
  on `POST releases` lets the registry refuse at once, as
  `repository_refused`, a repository another publisher releases from
  (recorded 2026-11-07).
- **Its failures** are `package_not_found`, `release_not_found`,
  `archive_not_found` and `release_request_not_found` (404), `not_in_log`
  (404, also for a release logged after the size asked about),
  `size_past_head` (422, a size past the head or sizes the wrong way
  round) and `repository_refused` (422, not a repository reached over
  HTTPS). `POST releases` and `POST decode-failures` answer 202, the others
  200.
- **`POST fingerprints/query`** is how `jadpo suggest` finds an app's
  copy of a published function ([Functions that already
  exist](14-tooling.md#functions-that-already-exist)). It sends prefixes,
  at most 1,000 a request and each five lower-case hex digits, never a
  fingerprint, and the registry answers each prefix's whole bucket, so it
  learns nothing of which function an app holds; a prefix of another
  length, or more than 1,000, is 422 `invalid_input`. The fingerprints are
  the `source` ones `jadpo package verify` writes for each release
  (recorded 2026-11-08).
- **`POST decode-failures`** holds a shape and never a value. `shape` is a
  list of at most 1,000 members, each a `path` of at most 256 bytes from the
  answer's root, `$.data[].id`, and its `kind`: `object`, `list`, `text`,
  `number`, `bool` or `null`. A member name stands for itself only when it is
  letters, `_` and `-` of at most 64 bytes, starting with a letter; any other,
  a map keyed by a customer's id for instance, is `*`, so a value can't leave
  as a name. Anything else is 422 `invalid_input`.
- **The lock's `registry` source** records the scoped name:
  `package Postcodes.v2 version 2.1.0 registry @acme/postcodes digest
  sha256:…`.
- **The registry application's served OpenAPI is checked against this
  table** by a conformance test, `jadpo package protocol <document>`
  ([Tooling](14-tooling.md#jadpo-package-protocol)), also run against a
  local registry built from the same table, so neither side drifts. Every
  row must be served below `/registry/v1/` with its placeholders, query
  members, body, status, answer and failures, open to a caller who hasn't
  signed in, and nothing else but `openapi.json`; shapes are compared
  through any `$ref`, and what a Jadpo application adds that the table
  doesn't constrain (the runtime's shared failures, `x-jadpo-` keywords,
  an `Idempotency-Key` header) is left alone.

## The verifier
<!-- topic: the-verifier -->

The verifier is `jadpo package verify`, the same tool authors run, in a
container image published with each Jadpo release and pre-release, under
its own version, and each pre-release's also as `pre-release`, so a
compatibility run can ask for the newest. A package's tests and
examples are code from anyone, so the verifier is built around where that
code runs and what can come back from it.

- **`jadpo package verify <folder> --previous <folder> --json`** runs the
  publishing bar and writes everything a release shows: the bar's rows,
  surface, facts, change record, the fingerprints of every public function
  and declaration, the previous release's examples and tests run against
  the new code, and the Jadpo release it was checked with. `--publisher
  <handle>` says who it is being released for, and the bar's `publisher` row
  fails when `package.jadpo` names anyone else.
- **`--serve`** answers the registry, reached over HTTPS with a credential
  the registry holds. Each request names a repository, a commit and the
  previous release's digest. It fetches over git with network to the git
  host only, then verifies in a process with no network at all. It never
  follows a redirect: a repository whose address sends git elsewhere, as a
  renamed or transferred repository's old address does, is
  `repository_refused`, since the registry checks who a version comes from
  by the address it was given.
- It is reached from the registry as an ordinary connection to a
  provider package, so the registry needs no feature an app doesn't have.
  Verifying takes longer than a call may, so a verification is started and
  asked after.

| Request | Answers |
|---|---|
| `GET /health` | `{ "status": "ok" }`, the only answer with no credential |
| `POST /v1/resolve` | Given `repository` and `tag`, the `commit` it points at, for a tag being published and to tell when one moved |
| `POST /v1/verifications` | Given `repository`, `commit`, `previous_digest` (`null` for a first release) and `publisher` (the handle it is being released for; absent or `null` when that isn't known), starts one and answers 202 with its `id`. The same four name the same one |
| `GET /v1/verifications/{id}` | Its `state` (`verifying`, `checked`, `could_not_check`), its `result` once checked and its `failure`'s `code` and `message` if it couldn't be |
| `GET /v1/verifications/{id}/source` | For a release that passed, what a model reads to write [its account](#what-a-release-shows): `files`, each with its `path` and `text`, and `truncated` |
| `GET /v1/verifications/{id}/diff` | For a release that passed, what a model reads for what the facts can't show: `diff`, as `git diff` writes it against the previous release, `null` for a first release, and `truncated` |

`result` has every field, `null` or empty where it has no value: `passed`,
`package`, `version`, `bar`, `problems`, `surface`, `facts`, `descriptions`,
`change_record`, `fingerprints`, `fixes`, `previous`, `conformance`, `jadpo`,
`checked_with`, `left_out`, and for a
release that passed its `digest` and `archive`: the tar archive of
[`GET archives/{digest}`](#the-registry-protocol), in base64, which is how
the registry comes to hold a release's files. A release whose whole answer
wouldn't fit that 10 MiB fails too, rather than pass and never arrive.
`descriptions` holds the package's description as `package` and each public
declaration's as `declarations`, a list of `name` and `description` (`null`
where it has none), so the registry shows them without reading them back
out of `surface`; it is `null` until the package compiles (recorded
2026-11-07). `fixes` is what [`jadpo fix`](14-tooling.md#jadpo-fix) would
change, empty when it has nothing to do: for each finding its `declaration`,
`rule`, `path`, `line`, `standard`, the `fixes` it takes (`swap`, `rename`)
and `swap`, the files a swap changes as `jadpo fix --json` lists them, `null`
when it can't be swapped or a swap would add an error. A rename waits on the
name its author picks, so it is offered and not previewed. It comes from the
source, so the second run can't change it. `jadpo package verify --json` gives
the same. `conformance` is each capability's suite as the second run ran it
([Proving a package works](#proving-a-package-works)): its `capability`,
whether it `conforms`, what it ran `against` (`recordings`), its `cases`
(each `case`, `state` and `detail`), the `problem` that stopped it, `null`
when none did, and `digest`, the release's, for a release that passed and
`null` otherwise; it is empty for a package that fills no capability. It is
kept with the release and not in `facts`, since every `jadpo` already
released reads a release's facts strictly. The source and the diff are asked for on their own, since neither would fit
beside the archive; each is at most 8 MiB of its answer, past which
`truncated` says some was left out. They are what the package's author wrote,
so a model reads them as data. `could_not_check` says nothing
of the release and can be asked for again: `repository_refused`,
`commit_not_fetched`, `previous_not_found`, `previous_digest_mismatch` or
`verifier_failed`. Its other failures, in the [failure
envelope](07-http.md), are `unauthorized` (401), `repository_refused`,
`commit_refused`, `tag_refused`, `digest_refused`, `publisher_refused` and
`invalid_body` (422),
`tag_not_found` and `verification_not_found` (404), `repository_unreachable`
(502) and `verifier_busy` (503, when 16 are waiting).

**What a commit may hold** is decided from its tree's listing, before any of
it is written anywhere. A release holds `.jadpo` source, `.jadpo_record`
records, `GUIDE.md` and `CHANGELOG.md` at its root, `.json` files under a
`recordings/` folder and a `jadpo.lock` in a folder such as `sample/`, all of
them text, whose archive comes to at most 7 MB and 10,000 files, since the
registry, a Jadpo application, receives it in base64 in an answer of at most
10 MiB. Any other file, a
symbolic link or a submodule refuses the commit
([`publish.file_not_allowed`](../errors/publish.file_not_allowed.md),
[`publish.too_large`](../errors/publish.too_large.md)). What a repository
needs for itself, hidden files and folders and a root `README`, `LICENSE`,
`LICENCE`, `COPYING` or `NOTICE`, is left out instead: it isn't in the
archive or the digest, and `left_out` lists it. A `NOTICE` is the file
Apache-2.0 asks a work to carry beside its licence, so a release may hold
one as it holds a `LICENSE`. `jadpo package verify <folder>` has the
same `files` row, so a local pass is a pass here.

**Where its code runs.** Each pass runs in a sandbox of its own, sharing
nothing with another pass or another verification:

| | |
|---|---|
| Network | None: a network namespace of its own |
| The machine | Nothing but the system's programs, read-only, and the release's folders, read-only |
| Its own files | A temporary folder of at most 512 MB, in memory, gone when it ends |
| The verifier | None of its variables, the credential included, and no sight of its process |
| Limits | 300 seconds of CPU, 600 seconds, 3 GB of memory, 256 MB in one file, 4,096 processes, 1,024 open files, 32 MB of output |

One verification runs at a time, so one package can't take another's time or
memory. A run stopped at a limit fails the release with the bar's `limits`
row.

**What it can't choose.** `jadpo package verify` runs twice: first with
`--no-run`, which runs none of the package's code and gives the surface,
facts, fingerprints, version and the change record from its source; then
whole, for what running shows, the examples, tests, recipes, decoders and the
previous release's. A row the first decided is taken from the first, and
if the second says anything else about what the first decided, the release
fails with the bar's `agreement` row, so code that took over its own process
still can't change what the release shows. The digest and archive are the
verifier's own work, from the commit's files.

**Reaching a repository.** A repository is an `https://` address at a host
name, on the default port, with no credential. Every address the host has
must be public: this machine, private networks and a cloud's metadata service
are refused, and `git` is handed the address that was
checked, so a name that changes afterwards reaches nothing else. It follows
no redirect and runs no hook, filter or submodule, and a commit is read from
the object store, never checked out. A previous release comes from the
registry's `GET archives/{digest}` and is used only once its files have that
digest.

**Which Jadpo.** It checks with the release its image carries, which is the
newest once deployed. When the package's `jadpo:` names another line, it also
runs the bar with that line's newest release, fetched and checked as a
project's own `jadpo` is, as the bar's `declared jadpo` row and an entry in
`checked_with`. A release too old to have `verify` can't say, and the row
says so. What a release shows always comes from the newest.

**Running it.** `jadpo package verify --serve [--listen <address>]
[--registry <url>]` needs the credential in `JADPO_VERIFIER_TOKEN`, of at
least 32 characters, and serves only on Linux with
[bubblewrap](https://github.com/containers/bubblewrap); it confirms a program
in its sandbox has no network before it listens, and otherwise refuses with
[`cli.verifier_start_failed`](../errors/cli.verifier_start_failed.md). It
speaks HTTP on `127.0.0.1:8080` unless told otherwise: HTTPS is what stands in
front of it. `--registry` names the registry it fetches previous releases from,
`https://jadpo.dev/registry/v1/` unless told otherwise.

**Where the registry runs it.** jadpo.dev runs the image on Cloudflare
Containers, behind a small Worker at `verifier.jadpo.dev` that holds the
credential and ends HTTPS. A container sleeps when nothing has asked it anything
for a while, and a verification lives in its memory. The registry asks after a
running verification each minute, which keeps the container awake until the
verification ends; a finished verification is gone once the container sleeps,
and the registry has kept its result by then.

## Connecting in `app.jadpo`
<!-- topic: connecting-in-app-jadpo -->

A connection is how your app reaches a database, a mail server or a
provider's API. You declare each one once, in `connections:` in
`app.jadpo`. Each entry is either a built-in driver (`driver: Driver.x`)
or a package (`package: X.vN`), with the typed settings that driver or
package declares. A connection to a package also names the domains whose
actions may call it, the credential from `config.jadpo`, and which of the
package's hosts to use.

Here is one connection to a provider's API, with everything it needs. Acme
Couriers publishes no package, so the app describes its API itself in
`shared/providers/`. `package:` names that package, by its name and version.
`couriers` is your name for the connection, and `shipping` is one of your
domains.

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

An action in `shipping` calls it. `use app` brings in the connection, and
`use shared/providers/acme_couriers` brings in the package's names.

`domains/shipping/actions/book.jadpo`:

```jadpo check project=connecting-one file=domains/shipping/actions/book.jadpo
use app { couriers }
use shared/providers/acme_couriers

/// Books a collection with the courier, through its connection.
action book(request: AcmeCouriers.CreateBooking) -> AcmeCouriers.Booking {
    return couriers.bookings.create(request)
}
```

A fuller `connections:` block uses more of the keys, which the list after it
explains. `Stripe` and `ExchangeRates` stand for packages an app has installed:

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

- **`domains:`** lists the domains whose actions may call the connection.
  No other domain can.
- **`environment:`** is a `ProviderEnvironment` setting, `.sandbox` or
  `.live`, which picks between the package's hosts. Calls are HTTPS only,
  and redirects and proxies are always refused.
- **The credential** is a `secret: true` setting
  ([Secrets](10-configuration-and-time.md#secrets)). The package
  says how it is sent, and code can never read it. For a provider that
  acts for each user, the credential is an `OAuthGrant` instead.
- **`host:`** gives the address of a package with no fixed host: another
  Jadpo app, a self-hosted product, or a service already running
  elsewhere.
- **`timeout:` and `retry:`** override the default time limit and retries.
  `max_concurrent:` may lower the package's limit on calls at once.
- **`webhooks:`** gives the webhook secret and, for webhooks that need a
  reply, `replies:` (see "Receiving from outside", further down this page).
- **`polls:`** changes a poll's interval, **`erasure:`** names the field
  holding the person's key at this provider, and **`development:`** lists
  what reaches the sandbox in `jadpo dev`. Each has its own section below.
- **`outbound:`** grants a
  [service run by Jadpo](#running-a-service-in-a-container) the hosts its
  package asks for.
- **A package's own `settings:`** are given by name, such as
  `message_stream: "outbound"`.

Two versions of one package are two connections, used side by side while
callers move across. A library package needs no connection: any domain
brings it in with a `use` line.

Two connections: one to the app's own integration with fixed live and
sandbox hosts, and one to an integration with no fixed host, reached at
the address a setting gives and taking a setting of its own. The
`package:` line names the package by its name and version, as the lock
does, with no `use` line.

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

A package declares its own settings in `provider.jadpo`'s `settings:`, each
a plain value (`Text`, `Int`, `Decimal`, `Bool` or `Duration`), and every
connection to it gives each one by name, written out or read from a
setting of that type (`account: config.ledger_account`), unless the
setting has a `default:` (`account: Text { default: "shop" }`).

A connection's name shares one namespace with the app's domains and
libraries, so `billing.<name>` always means one thing. A connection named
like a domain or a library is an error, reported at the connection,
because that is the name you can change in `app.jadpo` without moving any
code:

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

The network report lists every host your app can reach, so a reviewer
sees a new one before it ships. `jadpo check` writes it to
`build/report/network.md`, with a `.json` twin, once the connections
read cleanly. Each row gives a host, the connection that reaches it, when
(a package's environment setting picks its live or sandbox host), what
for (a package, or a driver's capability) and the domains that use it.

A new host needs a person: `jadpo check` keeps the same hosts, by
connection, in `network.jadpo_record` at the root, and a host a
connection reaches that it didn't on the default branch, a new
connection's included, needs an acceptance,
`couriers: NetworkChange.host_added`
([Acceptances](18-records-and-manifest.md#acceptances)).

The report is built for small diffs, as
[the permissions report](09-policy.md#the-permissions-report) is. Rows are
in order of connection and host, each host is shown as written, and there
are no times or totals. So a new connection or a changed host is a
one-line change in review. For the app above:

| Connection | Host | When | For | Domains |
|---|---|---|---|---|
| `couriers` | `https://api.acme-couriers.example` | `config.couriers_environment` is `live` | `AcmeCouriers.v1` | `shipping` |
| `couriers` | `https://sandbox.acme-couriers.example` | `config.couriers_environment` is `sandbox` | `AcmeCouriers.v1` | `shipping` |
| `ledger` | the address in `config.ledger_address` | always | `Ledger.v1` | `billing` |

The runtime's one exception for the addresses customers register for
outgoing webhooks is listed once, as `outgoing_webhooks`, with the entity
whose records register them, for the domains whose events it delivers
([Outgoing webhooks](16-built-in-services.md#outgoing-webhooks)).

A database or cache connection is listed at the address in its `url:`
setting, for the domains whose entities it stores. A database's `For`
says `without TLS` when its connection says `tls: false`, and names the
setting its server's certificate is checked against when it names an
`authority:` ([PostgreSQL over TLS](05-data.md#postgresql-over-tls)). A
store of files on the disk driver reaches no host and isn't listed. A
package Jadpo runs (`runs:`) is listed as the service it runs from its
image. A Matter connection that makes Jadpo a border router has a row for
its Thread network too ([Jadpo as a border
router](#jadpo-as-a-border-router)).

Each host a connection's `outbound:` grants its service is a row of its
own, for the package's service, `` `Gotenberg.v9`'s service ``.

## Calling
<!-- topic: calling -->

Your app reaches an outside service, such as a courier's API, through a
**connection**: a named entry under `connections:` in `app.jadpo` that
says which package to use, which of your domains may use it and which
credential it sends
([Connecting in `app.jadpo`](#connecting-in-appjadpo)). A domain is one
business area of your app, in its own folder under `domains/`. The
example below declares a connection named `couriers`.

There are two kinds of package
([Kinds of package](#kinds-of-package)):

- A **provider package** describes one outside API at one version: its
  operations, grouped into resources such as `bookings`, and their types
  and failures. You call it through a connection.
- A **library package** is plain shared code with no service behind it,
  such as a postcode parser. You call it through the package's name.

### Calling a provider

You call a provider's operation as `connection.resource.operation(input)`.
`couriers.bookings.create(request)` calls the `create` operation of the
`bookings` resource, through the connection `couriers`. A file brings the
connection in with `use app { couriers }`. A provider package's public
action is called the same way, as `connection.action(input)`.

Only actions may call either. An action is code that may change things,
such as writing records or calling outside, unlike a function, which only
computes a value ([Functions and actions](03-logic.md#functions-and-actions)).

A call can fail, so you write it with `attempt` or a `match`. `attempt`
passes a failure on to whoever called your action
([Passing a failure on: `attempt`](04-failures.md#passing-a-failure-on-attempt)).
After the call you list how each of the package's failures becomes one of
your app's own, written `condition: Failure`, as in
[Turning one failure into another](04-failures.md#turning-one-failure-into-another).

This sketch books a collection for a `Shipment`, a stored record of your
app that isn't shown, and saves the booking's id on it. The complete
example under [A call, step by step](#a-call-step-by-step) compiles.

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

`slot_taken` is the code of one of the failures the package declares for
the operation, under its `failures:`.

### Calling a library package

A library package's functions are called through the package's name, with
no connection, from anywhere a library may be called:

```jadpo fragment
// domains/accounts/actions/save_address.jadpo
use packages/postcodes

var postcode: Postcodes.UkPostcode = attempt Postcodes.uk.parse(input.postcode) {
    invalid_postcode: AddressInvalid
}
```

### Types

The types come from the package, and your app writes none. The checker
compares what you send with what the operation takes. At runtime a
response is checked only for the fields your code reads, so a provider
adding or changing other fields breaks nothing.

An operation's input holds the package's own types and the built-in ones, so
passing your app's own object is `type.mismatch`, with one exception. Some
providers take values of any shape the account chooses, as Postmark's
template variables and Stripe's metadata are. A package declares such a field
as `AnyObject`
([Other built-in types](02-values-and-types.md#other-built-in-types)), and your
app gives it any of its own object types, sent as that type's JSON:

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

Postmark is sent `"TemplateModel": {"name": "Ada", "product_name": "Shop"}`:
the object as your app's contract writes it, a field that is `none` left out
as the package's own are. What it holds is checked where it is given, since
the package's input doesn't say: a `File` in it is sent as its bytes and a
`FileContents` as its Base64, as below, and a `Password` is
[`type.password_sent_to_provider`](../errors/type.password_sent_to_provider.md).
Only an object type is an `AnyObject`, so text or a list there is
`type.mismatch`.

`AnyObject` is written only as a field of a provider package's object type,
`AnyObject` or `AnyObject?`, and only an operation's `input:` holds that type.
Nothing records which type an `AnyObject` was given, so its JSON can't be read
back as one: anywhere else, an operation's `output:`, an event, a webhook's
`reply:` or your app's own types among them, is
[`type.any_object_outside_input`](../errors/type.any_object_outside_input.md).

A `File` is the store and key its bytes are under, and neither the store nor
the key crosses to or from a provider, however deep a type holds the file
([What a `File` holds](16-built-in-services.md#what-a-file-holds)):

- In an operation's `input:` or a webhook's `reply:` it is sent as its bytes,
  Base64 in the JSON as `Bytes` is, read whole from its store as the call is
  made, or once the reply's action has committed. A file over `store.read`'s
  10 MB, or one whose bytes are gone, is a fault, and nothing is sent.
- In an operation's `output:` or `wire_output:`, or a webhook's event, it is
  `type.batch_input`, since a provider could name any file.

A secret value given to an operation goes out as itself, but a `Password` only
once a person has signed it off at the call, and a webhook's `reply:` holds
none at all
([Sending a password to a provider](19-standard-library.md#sending-a-password-to-a-provider)).

A file's bytes do go out: an operation's `input:` may hold the `FileContents`
`store.read` gives, sent as its Base64. It doesn't come back, so an `output:`,
a `wire_output:` or a webhook's event holding one is `type.batch_input`
([`store.read(file)`](16-built-in-services.md#storereadfile)).

### Failures

Map a package's failure at the call to give it your app's meaning. A
package failure you don't map becomes a fault: a problem outside your
code that the runtime raises, which never appears in your `fails` list
([Faults](04-failures.md#faults)). To change a package failure's code, not
just its message, map it to your app's own failure at the call.

The runtime also raises failures of its own on any outside call, whatever
the package declares:

- `misconfigured` when the provider rejects the credential;
- `unavailable` when the provider surely did nothing;
- `outcome_unknown` when the provider may have acted.

A call that gets no answer in time is `timed_out`. You may map
`timed_out` to one of your own `unavailable` failures only on an
operation that is safe to send again
([Retrying a call, and timing out](#retrying-a-call-and-timing-out)).

### Idempotency keys

An idempotency key lets a provider recognise a request sent twice and act
on it once. The package says where the key goes, and the runtime supplies
it. You don't choose the key yourself.

Each call's key is built from what identifies this call. The action's key
is the client's `Idempotency-Key` header or the request's id in a route
([Idempotent writes](07-http.md#idempotent-writes)), and the delivery key in
subscribers and schedules, which names the delivery being handled
([Delivery: at least once, safe to repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)).

The runtime never sends that key as it is. It hashes it with the
application, the environment, the connection, the caller's scope (who is
calling, so one person's key never matches another's), the call's step
number and a key generation. The result is `jd1_` followed by 32 base32
characters of a SHA-256, 36 characters in all. Where the provider takes
fewer, it is cut to the package's `max_length:`.

So when two callers send the same `Idempotency-Key`, a provider that keys
requests by account never takes one for a repeat of the other.

### Time limits and retries

By default a call may take 3 seconds (`timeout:`) and is tried up to 3
times within 30 seconds (`retry: { attempts: within: }`). The wait between
tries doubles each time, with some randomness (exponential backoff with
full jitter): at most 200 milliseconds before the second try and 400
before the third.

A route has 10 seconds by default, its deadline, which the route's
`deadline:` changes ([Time limits](07-http.md#time-limits)). Three
3-second tries and their waits take less than 10 seconds, so a route
making one call needs no `deadline:` of its own. Retrying never runs past
the route's deadline: a wait that would end after it stops the retrying,
and the last answer stands. In background work, retrying stops at
`within:` or when the work's own time budget runs out, whichever comes
first.

Only safe repeats are retried: the request never left, the provider said
it did nothing (honouring `Retry-After`), or the call is idempotent.
[Retrying a call, and timing out](#retrying-a-call-and-timing-out) has
the details.

The package's rate limits space calls out before the provider refuses
them. `max_concurrent:` caps how many calls run at once per app
instance. Further calls wait, and a subscriber delivery that is waiting
is retried later
([How polls and `max_concurrent:` run](#how-polls-and-max_concurrent-run)).
Heavy work such as PDF rendering runs in subscribers, never in the
route.

### Pages of results

A list operation returns a `Page<T>`
([Pages](06-reads-and-writes.md#pages)). The package says how the
provider pages: its output is read as the page's `items` and its `next`
cursor, and its input has one `PageCursor` field, where `page.next` is
sent to ask for the next page. Work over many pages uses
`batches.each(from:, each:, finished:, key:)`, which pages through in the
background and resumes where it stopped
([Walking records or a provider's list](12-jobs-and-events.md#walking-records-or-a-providers-list-batcheseach)),
and a file helper's write, such as `json_lines.write`, takes the same
`from:` to write every page into a file
([Data formats](19-standard-library.md#reading-and-writing-a-files-rows)).
When `batches.each`'s `each:` action makes outside calls, the run takes
the list one item at a time, so the page's item type needs an `id` field
holding the provider's own ID for each item, which keys the item's calls
and keeps the run's place on its page
([Items that make outside calls](12-jobs-and-events.md#items-that-make-outside-calls)).
A package whose provider pages by a cursor serves a walk best: one that
pages by offset can pass items over when each item leaves the list as
it is done, since every item that leaves moves later ones onto pages
already read.

### Calls and writes

In an action, calls that change something come before any write. The
writes commit after the last call returns. If the commit fails, the
action runs again, and so do its calls, under the same keys. No
transaction is open while a call is out. Reads before the call use a
snapshot closed before the call, and a write to a record loaded before it
checks the row is unchanged
([Outside calls hold no transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).

A changing call with no idempotency key must be the only changing call
in its action.
Several keyed calls follow
[Several changing calls through a package](#several-changing-calls-through-a-package).
Work that must follow a write emits an event
([Emitting an event](12-jobs-and-events.md#emitting-an-event)).

### A call, step by step

Here an action calls an operation through the connection `couriers`,
declared in `app.jadpo`. The action is in `shipping`, a domain the
connection lists. It builds the package's own input type through the
package's name. It maps the package's `slot_taken` failure to the app's
`CollectionSlotGone`, a failure of the same kind (`conflict`). The
runtime's driver for the package's protocol, native code that speaks
JSON over HTTP, sends the call; how it is sent and read is under
[Decoding](#decoding).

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

- **Mapped at the call.** Each arm of the call's `attempt` is keyed by the
  code of one of the operation's `failures:`, and names the app's failure
  of the same kind. The action fails with the app's failure, and the
  provider's failure is kept as its internal cause, for the logs. A
  failure no arm maps is a fault when it comes, and is never passed on, so
  a package failure is never in the app's `fails` list. A `match` on the
  call handles the package's failures by name, as for a library function.
- **The runtime's own failures** come as they would for any outside call.
  `misconfigured` means the provider rejected the credential, or the
  address is one the runtime won't send to.
- **`unavailable`** means the call can safely be made again. The provider
  surely did nothing: it answered `408` or `429`, or said the key is
  still in use, or the call never left. A call with an idempotency key
  that may have acted is `unavailable` too, since sending it again under
  the same key is safe.
- **`outcome_unknown`** means a call with no key may have acted: the
  provider answered with a server error, or didn't answer in time.
- **Sent once no transaction is open.** The call goes out through the
  capability seam, the one place in the runtime that makes outside calls,
  where each call is logged and keyed. What the action has only read
  before the call is a snapshot, closed before the call goes out. Its
  writes run in a transaction opened after the call, which holds each
  record loaded before the call to the row version it was loaded at
  ([Outside calls hold no transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).
- **A call after a write.** A call made after the action's first write is
  never sent: it is the fault `call_in_transaction`. `jadpo check`
  refuses a write placed before a later call (`data.write_before_call`),
  so checked code never meets the fault. If a record changes while the
  call is out, the action runs again, and the call is repeated under its
  key. An item of a batch whose `each:` action calls a provider is a
  batch of its own ([How a run is kept](12-jobs-and-events.md#how-a-run-is-kept)).

### Retrying a call, and timing out

Here the connection sets `timeout: 5s`, so each try may take five
seconds, and `retry:`, which tries the courier up to four times within 20
seconds. Looking up a parcel changes nothing, so it is safe to send
again, and the action maps `timed_out:` at the call. A lookup the courier
never answers in time, on any try, is the shop's own
`CourierUnavailable`.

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

- **What is sent again.** A call that never left, or that the provider
  said did nothing (`408`, `429`, its key still in use), whatever it
  changes; and one that may have acted (a server's error, no answer in
  time) only when it changes nothing or takes its package's key, sent
  again unchanged under the same key. A change with no key that may have
  acted is never sent again: it is `outcome_unknown`.
- **How long it waits between.** 200 milliseconds before the second
  attempt, doubled before each after it, each wait drawn evenly from zero
  to that (full jitter); a provider's `Retry-After` in seconds instead,
  where it gives one. A wait that would end after `within:`, or after
  what is left of the route's deadline or of background work's budget,
  ends the retrying, and the last answer stands. Each attempt is logged
  as a call of its own.
- **`timed_out:`** turns the runtime's `timed_out` into one of the app's
  own failures of kind `unavailable`, once every attempt has gone
  unanswered in time. The runtime's `timed_out` is kept as its cause. You
  can map it only on an operation that changes nothing or is
  `idempotent: true`. Mapping it on an operation that changes something
  with no key is the error `failure.unknown_mapping`.
- **A timeout you don't map** is `unavailable` where the call was safe to
  send again, and `outcome_unknown` where it wasn't.

## Decoding
<!-- topic: decoding -->

Providers often send values in odd forms: a date as Unix seconds, a
number as text, money as a whole number of pence, a temperature as a bare
number of degrees. Decoding turns these into proper typed values, so your
code only ever sees an `Instant`, a `Decimal`, `Money` or a
`Temperature`. The package declares how each value is written on
the wire, and the runtime decodes it.

Decoding is one of two kinds of conversion. To tell which one you need,
ask: is it needed to make the value mean what the provider's
documentation says it is?

- **Yes: decoding.** Dates as Unix seconds, numbers as text, lists as
  `"a,b,c"`, an envelope around the real object, an error inside a `200`,
  a columnar table that is really a list of rows, or Stripe's
  `amount: 1250, currency: "gbp"`, which is really money. **The package
  declares it and the runtime does it.**
- **No: translation.** Turning a correct value into the shape one app
  prefers. **Your app's action does it, with an explicit call.**

Decoding is declared on fields and on operations:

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
| `wire: Wire.x` | A field | One of the built-in encodings: Unix seconds and milliseconds, ISO dates, numbers as text, a quantity as a number in a named unit, money in minor or major units, durations as seconds, percentages as numbers, joined lists, base64, JSON inside a string. A fixed list extended by Jadpo releases |
| `decode:` and `encode:` | A field | A pure function pair from the package's own `libraries/`, for anything else; checked to round-trip at publish |
| `wire_output:` and `decode:` | An operation | The response as sent, and a pure function turning it into `output:`; run over every recorded response at publish |
| `output: Bytes` | An operation | The answer's whole body is the value, whatever it holds, as a provider that answers with a file sends it: a PDF, an image ([An answer read whole](#an-answer-read-whole)) |
| `output_at:` | An operation | The path of the real object inside an envelope |
| `failed_when:` | An operation | A `200` answer that is really a failure, by a path and the value that marks it (`ok` is `false`); the failure is then read from `error_code:` as a refusal's is ([A provider's failures](#a-providers-failures)) |

- **A field without `wire:` is written as Jadpo's contract writes it.**
  The contract is the one JSON form each standard type has at every
  boundary ([Standard library](19-standard-library.md)). A standard type
  in a provider's request, response or webhook is encoded that way, by
  the same codec a route's request body goes through. So an amount is
  `{"amount": 1250, "currency": "GBP"}`, and a quantity keeps its unit.
  Write `wire:` only where the provider uses another encoding.
- **Byte formats stay in the runtime**: JSON, form-encoded, multipart,
  and XML for a reply its provider takes as XML
  ([Replies in XML](#replies-in-xml)). Package functions reshape values,
  never bytes.
- **Decoding is lazy where it can be.** A field decoder runs only when
  code reads the field. A whole-response decoder reads what it reads, so a
  provider adding fields it ignores breaks nothing.
- **A value that won't decode is a fault** naming the operation and
  field, as a field that doesn't match its type is. Contract runs against
  the sandbox catch it before production does.
- **App tests script the clean type**, never the wire shape. The
  package's own tests and recordings cover its decoders. Webhook payloads
  decode the same way.
- **The importer can't see most of this**, so the agent adds it with the
  other corrections, and `jadpo package record` confirms it against a
  real response.
- **The compiler can't police the line between decoding and
  translation.** The surface shows both the wire type and the output type,
  so the published documentation and the review make it visible.

### An answer read whole

An operation whose `output:` is `Bytes`, or a type built on it, reads its
answer's whole body as its value. That is how a provider that answers with
a file itself is read, as Gotenberg answers with a PDF:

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

- **Every byte as sent.** A success's body is the value whatever its
  `Content-Type`, and the request asks for any type (`Accept: */*`). A
  refusal is read as any refusal is ([A provider's failures](#a-providers-failures)).
- **Nothing in it is looked into.** Such an operation gives no
  `output_at:`, `failed_when:`, `wire_output:` or `decode:`, and its
  output is never `Bytes?`: the body is always there, if empty
  ([`package.operation_invalid`](../errors/package.operation_invalid.md)).
  A provider that answers JSON holding the bytes gives `output:` an object
  type with a `Bytes` field instead.
- **Carried as Base64.** Wherever an answer is kept as text, a step's
  record, the development call log, a recording and a fake's answer, it is
  the JSON text of its Base64, as Jadpo's contract writes `Bytes`.
  `jadpo package record` keeps it as sent, since no generated value stands
  in for a file's bytes; an app's test scripts the `Bytes` value itself.
- **At most 10 MB**, as `store.read` reads a file whole. A longer answer
  is a fault naming the operation, and isn't sent again, since it would
  only be as long again.

### Spellings: `wire_name:`

Write `wire_name:` on a provider package's field or enum variant only
where the provider's spelling differs from the Jadpo name. The runtime
then sends and reads that spelling. A field or variant gives its spelling
in its own block. Here `failed_when:` also reads the failure's code from
the provider's `error_code:`:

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

So `{"ok": true, "data": {"id": "b-1", "collectAt": "2026-10-20T09:00:00Z",
"partOfDay": "after-noon"}}` is read as a `Booking` with `collect_at`
and `part_of_day: SlotWindow.after_noon`, and `{"ok": false, "error": {"code":
"slot_taken"}}` as the operation's `SlotTaken`.

### The built-in encodings: `wire:`

A field names one of these sixteen built-in encodings with `wire:`:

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

Devices and many services send readings as bare numbers. A thermostat
that reports `{"ts": 1792400400.25, "temp_c": 21.5, "heating": 1,
"battery": 85}` is read with no code of the package's own:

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

The recording is the thermostat's answer as it sent it, which `jadpo
test` decodes whole. The app's code sees a reading taken a quarter of a
second after 09:00, a `RoomTemperature` of 21.5 °C, `heating` as `true`
and a battery at 85%. It never sees the provider's numbers, and an app's
own clients get each value as the contract sends it. How a quantity's
unit and money's places are read is under
[Quantities and money sent as bare numbers](#quantities-and-money-sent-as-bare-numbers).

### A field's own functions: `decode:` and `encode:`

For anything the built-in encodings don't cover, a field names a pair of
functions. `decode:` takes the value as the provider sends it and gives
the field's type, failing when it can't. `encode:` turns the field's type
back, without failing. Both live in the package's own `libraries/`, so
they may be internal:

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

An operation's `wire_output:` is the whole answer as sent, read from
inside `output_at:`. Its `decode:` turns it into `output:`:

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

An action that reads one field of an answer decodes that field alone. So
`{"id": "p-1", "status": "held", "collectAt": "soon", "slot": "NOON"}` is
read for its `status`, even though its time and its window would never
decode:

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

Some providers send a standard type's parts as separate members of the
object that holds it. Stripe sends `"amount": 1050, "currency": "gbp"`
beside a charge's other members. In Jadpo that is one field, whose
`wire_parts:` names the member each part is read from and written to. The
field has no member of its own on the provider's wire. Fields may share
one part's member, as a charge's amounts share its currency:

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

So `{"id": "ch_1", "amount": 1050, "amount_refunded": 250, "currency":
"gbp", "lat": 51.5, "lng": -0.125}` is read as a `Charge` of £10.50, with
£2.50 refunded, at a merchant at 51.5° N, 0.125° W. A `Charge` is sent
back as those six members, the currency once. Two amounts in different
currencies can't be sent, since they share one member, and the call
stops as one that doesn't encode.

A `Point` is read from its `latitude` and `longitude`, which GeoJSON
would send as a pair. Any other standard type made of named parts is read
from those parts: `Money`'s `amount`, in minor units, and `currency`;
`InstantRange`'s `start` and `end`. A field none of whose members is sent
is `none` where it may be, and one with only some is a fault naming the
missing member. Everywhere else, the field is written as the contract
writes its type.

### How decoding runs

- **Where they apply.** On the provider's wire: an operation's input,
  its answer and its webhooks. Everywhere else, a
  `json.write`, a route's answer or an event's payload, the field is
  written as the contract writes its type, so the app's clients never see
  a provider's encoding.
- **Run at the call's site.** A field's `decode:` and `encode:`, and an
  operation's `decode:`, run on the executor where the call is made, as
  any function the action calls would; one that fails, or gives no value,
  is a fault naming the operation and the field, never the value.
- **Only the fields read.** The answer to a call held in a variable that
  code only reads fields of (`tracked_parcel.status`) is decoded for those fields
  alone; returning it, passing it on, or anything else uses it whole.
  Fields further in are decoded with the field that holds them. An
  answer decoded whole by an operation's `decode:` is read whole.

## Quantities and money sent as bare numbers
<!-- topic: quantities-and-money-sent-as-bare-numbers -->

This is the detail behind two of [the built-in encodings](#the-built-in-encodings-wire):
a quantity a provider sends as a number in some unit, and money it sends
as a decimal number of pounds, euros or dollars.

### A quantity in a named unit: `unit:`

A provider that sends a quantity as a bare number always means some unit:
degrees Celsius, kilowatt-hours, grams. The field names that unit with
`unit:`, a unit of the quantity's kind, beside `wire: Wire.number` or
`wire: Wire.text`. The number has no unit of its own, so Jadpo can't
guess one, and the field must say it.

- **Reading** converts the number to the kind's base unit exactly, and
  rounds half to even to the kind's scale, as `units.of` does
  ([Physical quantities](19-standard-library.md#physical-quantities)):
  `21.5` degrees Celsius is 294.65 K, and `70.1` degrees Fahrenheit is
  held as 294.317 K. A measurement finer than the kind keeps is rounded,
  never refused.
- **The type's rules apply to the result.** A reading outside its type's
  `min:` and `max:` is a fault naming the rule, `min` or `max`. A number
  past what the kind can hold is the fault `max`, never a defect as an
  overflow in code is, since it came from outside.
- **Writing** sends the value in that unit, the number worked out as
  `text.format` works it out for that unit: exact where the conversion
  ends within the places the kind's scale gives, and otherwise rounded
  half to even to one place fewer. So a reading taken in an inexact unit
  goes back as it came: 294.317 K is written as `70.1` degrees
  Fahrenheit. `Wire.number` writes the JSON number with no trailing
  zeros, and `Wire.text` the same digits as text.
- **A difference is its own kind.** A field holding how far a
  temperature moved is a `TemperatureDifference`, with a unit from
  `TemperatureDifferenceUnit`, so `2` degrees Celsius of difference is 2
  K, never 275.15 K.

A quantity field with `Wire.number` or `Wire.text` and no `unit:`, a
`unit:` of another kind, and a `unit:` beside any other encoding or on a
field that isn't a quantity, are each `package.wire_invalid`. A quantity
field with no `wire:` is sent as the contract sends every quantity, with
its unit named, so `unit:` is needed only where the provider leaves the
unit out.

### Money in major units

Many services send an amount as a decimal number of pounds, euros or
dollars, `12.50`, rather than in pence or cents. A `Money` field whose
type fixes its `currency:` reads that with `wire: Wire.number`, or with
`wire: Wire.text` for `"12.50"`. The currency's number of decimal places,
its minor unit, comes from the currency itself: two for `Currency.gbp`,
none for `Currency.jpy`, three for `Currency.bhd`.

- **Fewer places are exact:** `12.5` and `12` are £12.50 and £12.00,
  since a JSON writer drops trailing zeros.
- **More places are refused, never rounded.** `12.505` for pounds is the
  fault `too_many_places`, the failure `money.of` gives for the same
  amount ([Money operations](19-standard-library.md#money-operations)).
  So is `12.500`, which writes more places than the currency has, as
  money's text refuses it. Rounding money a provider sent would change
  what was charged.
- **The type's rules apply,** as for any field: an amount outside its
  `min:` and `max:` is the fault `min` or `max`, and one past `Money`'s
  limit the fault `max`.
- **Writing** sends exactly the currency's places: `12.50`, `500` for
  yen, as a JSON number or as text.

So a tariff's `"price_per_kwh": 0.245` is refused, and `0.24` is 24p:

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

`Wire.number` or `Wire.text` on money whose type doesn't fix its
currency is `package.wire_invalid`, since the places it may have depend
on the currency. An amount in major units beside a member naming its
currency, `"total": 12.50, "currency": "gbp"`, is read by the operation's
own decoder ([A whole answer](#a-whole-answer-wire_output)); `wire_parts:`
reads the amount in minor units, as the contract sends it.

## A provider's failures
<!-- topic: a-providers-failures -->

A provider package declares the failures its provider refuses a call
with in `failures/`, and each operation lists the ones it can answer with
in `failures:`. The runtime reads a refusal, a `4xx` the driver doesn't
read as something else, as one of them. By default it reads the text at
the provider's `error_code:` as the failure's code: `slot_taken` is
`SlotTaken`.

Many providers send no such code. postcodes.io answers a postcode it
doesn't hold with `404` and a sentence, `{"status": 404, "error":
"Postcode not found"}`. A failure then says how its provider answers it:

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

A failure's code is still its Jadpo code, `postcode_not_found` from its
name. An app maps it by that code and a test scripts it by that code;
`wire_name:` is only how the provider writes it, as a field's
`wire_name:` is its spelling on the wire.

A refusal is the most specific failure of the operation that matches it:

1. one whose `wire_status:` and `wire_name:` both match;
2. one whose text matches, at any status: its `wire_name:`, or its code
   when it gives neither key;
3. one whose `wire_status:` matches and gives no `wire_name:`, whatever
   the text, or with none.

So `404 {"error": "Postcode not found"}` is `PostcodeNotFound`, an
answer of `"Invalid postcode"` with any status is `InvalidPostcode`, and
any other `404`, such as `"Outcode not found"`, is `NothingFound`. A refusal
no failure matches is a fault naming the operation and the provider's
code. Two failures of one operation read the same way are
`package.operation_invalid`, since nothing would tell them apart.

The app maps them at the call as any package failure:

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
That way a package can carry what someone who knows the API has learned,
written once and tested, without reaching into the apps that install it.

- **No state and no database.** A package owns no entities or tables and
  never reads or writes the app's data. Data a package fetches reaches the
  app as a return value or an event, and the app's own action writes it.
- **Package actions call only their own API.** A provider package may
  hold `public action`s in `actions/`. They call the package's own
  operations in any order, pass answers between them, use its pure
  functions, and return a result or fail. They can't emit app events, send
  email, call any other connection, or read configuration or secrets. The
  app calls one as `connection.action(input)` inside its own action, and
  answers there for a `Password` the action sends on
  ([Sending a password to a provider](19-standard-library.md#sending-a-password-to-a-provider)). One
  with several changing calls follows
  [Several changing calls through a package](#several-changing-calls-through-a-package).
  Inside a package, operations are named without the connection:
  `customers.create`.
- **Package subscribers on its own webhooks.** A package may subscribe to
  its own webhook events, call its own API to enrich them, and emit its
  own declared events, such as `Stripe.SubscriptionRenewed`.
- **Events only about the outside world.** A package emits events for
  webhooks, enriched webhooks and polls, never as a side effect of the app
  calling it. Where the app wants an event after a call, the app's own
  action emits it, where a reviewer sees it. So **an action that emits
  can't be `public`**: only the package's subscribers and polls run it.
  Package events travel through the app's outbox like any other.
- **Package code runs only when started**: by the app calling it, or by
  the outside world through a webhook or a poll the app subscribes to.
- **A package reads only its own code.** It names its own declarations
  bare, with no `use` line, and it may use the built-in types and the
  standard library, but nothing of the app that installs it: not `shared/`,
  a domain, a root file or another package. So a package means the same in every app, and
  the verifier, which checks it with no app at all, checks what each app
  runs. A value of the app's reaches a package only as an argument of the
  package's own types, or as an `AnyObject`
  ([Other built-in types](02-values-and-types.md#other-built-in-types)).
  The app's own integration in `shared/providers/` follows the same rule,
  so it can be published unchanged. A `use` line in a package, or a name
  only the app declares or written through another package, is
  [`package.reads_app`](../errors/package.reads_app.md).

A package's API can also be a container Jadpo runs, which isn't built yet:
[Running a service in a container](#running-a-service-in-a-container).

In this sketch, Stripe's package holds an action that makes several calls
in the order Stripe requires. Its subscriber `renewal` hears the raw
`InvoicePaid` webhook event, which isn't public, and runs
`announce_renewal`, which emits the public `SubscriptionRenewed`. The app
calls the action through its `stripe` connection:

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

Here a package's action calls its own operations, one of which the
package keeps to itself, and passes each answer to the next. The app calls
the action through its connection and maps its failure at the call. A
package action's changing calls are steps of the action that calls it
([Several changing calls through a package](#several-changing-calls-through-a-package)).
The choices are in "Package actions and recipes", further down this page.

The card can be declined after the customer was created. So the
package's surface lists `after_effect DeclinedCard` for
`start_subscription`, and the app's call of it gets the warning
`step.late_failure`: a point that can end `subscribe` for good once
something took effect ([Background work](12-jobs-and-events.md)). Here
the empty customer left behind is harmless, so the warning is declined
with that reason.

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

### A package subscriber, compiled

Here a package's subscriber hears an event its webhooks bring, which the
package keeps to itself. It runs the package's action, which looks the
subscription up through the connection the webhook came in on and emits
the package's own public event. The app's subscriber keeps that event.
The choices are under "Package subscribers and recipes in `sample/`",
further down this page. The event the action emits gives no `wire_name:`,
because `wire_name:` marks an event the provider sends.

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

A signed `invoice.paid` reaches `renewal` once, and its lookup is sent
through `payments` with that connection's credential. The renewal it
emits reaches `renewed` through the app's outbox.

### Polls

**Polling turns an API without webhooks into events.** `polls:` in
`provider.jadpo` names an operation, a default interval and the event
emitted when the answer changes. The runtime calls the operation on that
interval and keeps what it last saw, as runtime state, like webhook
de-duplication. It emits an event only when the answer changes. A poll
runs only while something subscribes to its event, and the connection can
change the interval: `polls: { latest: 6h }`.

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

Polls are for feeds that don't depend on your app's data, such as
exchange rates or a price list. To check each of your own records, such
as each parcel still in transit, write a schedule in your app that calls
the package, one event per record. A package can give that as a recipe.

Here a poll of Acme Fuel's price list emits the package's own public
`PricesPublished`, made from its answer. The operation takes nothing and
changes nothing. The connection polls it every six hours instead of once
a day, and the app keeps each change. `fetched_at`, which the event
doesn't carry, never counts as a change. The choices are under "How polls
and `max_concurrent:` run", further down this page.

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

The tick, the runtime's regular check for background work that is due,
calls `pump_prices.latest` through `fuel` with its credential once the
poll is due. It keeps `PricesPublished` and its deliveries only when the
prices changed, and tries a failed call again a minute later. Without the
subscriber the poll never runs. Under `max_concurrent: 1` a call waits for
the connection's slot, and a delivery that would call through it waits in
the outbox.

### Recipes

A package may ship `recipes/`: complete wiring examples (schedules, actions,
entities) that `jadpo package recipe <package> <recipe> --into <domain>`
copies into a domain, after which they are the app's own code. Each is
compiled and tested against the package's `sample/` app at publish and
listed in the surface. Library packages may ship recipes too.

> `jadpo package check`'s `recipes` row compiles each recipe on its own,
> copied into the one domain of the package's `sample/` app as `jadpo
> package recipe` copies it, the package placed as the sample's own
> integration, then runs the recipe's own tests there; a recipe that
> doesn't compile, or a test of it that fails, is shown at its own path,
> `recipes/<recipe>/...`, and a package with recipes and no such sample
> is `publish.sample_missing`. The choices are under "Package
> subscribers and recipes in `sample/`".

## Several changing calls through a package
<!-- topic: several-changing-provider-calls -->

Some jobs need several calls that each change something at a provider,
in order: create a customer, attach a card, start a subscription. If the
action stops halfway, a rerun must not do the first steps again. Jadpo
records each step before it is sent, replays the recorded answers on a
rerun, and stops the action as `diverged` if anything differs.

These rules apply to an app's action and to the package actions it
calls, which count as one sequence.
[Several changing calls in one action](12-jobs-and-events.md#several-changing-calls-in-one-action)
says where such an action may run, what's allowed in it, and when it's
warned; this topic adds what a package and its provider bring, and how a
record ends.

- **Words.** A *step* is one outside call made by an action from its first
  changing call on, numbered along the path the action runs, package
  actions' calls included. The *record* is the rows holding an action's
  steps, keyed by the action's key. A step is *in doubt* when it was
  recorded as sent with no answer recorded.
- **How many, and which.** An action may make up to 8 changing calls in
  order, counted on its longest path with package actions' calls included.
  Each must be `idempotent: true` in its package: it takes the key, or it
  is safe to repeat as it is (a `PUT` that replaces, a `DELETE`). A changing call with
  neither stays the only changing call in its action. A package action over
  the limit cannot be published.
- **The record.** Before a step is sent the runtime records its position,
  operation, a fingerprint of its request (over the typed value, not the
  bytes) and the time sent; when the answer comes, success or failure, it
  records the answer as the provider sent it, encrypted, at most 1 MB (a
  larger one is a fault naming the step). Provider reads after the first
  changing step are recorded the same way. Database reads are not, and
  reads before the first changing step are not.
- **Replay.** A rerun replays answered steps in order without sending them,
  decoding each stored answer with the current package. At each step the
  operation and the fingerprint must match, and at the end every recorded
  step must have been replayed; otherwise the action stops as `diverged`
  before anything is sent, naming the step, its operation and the top-level
  request fields that differ. A diverged action is held for an operator,
  not failed: deploying matching code and retrying finishes it.
- **Time.** Once a record exists, `clock.now` is the time stored in it (the
  first run's start) for every rerun, including the rerun after a failed
  commit ([Reads and writes](06-reads-and-writes.md)). A resumed action
  writes timestamps from when it began, which is also when the provider
  acted. Before the first changing step a rerun takes a fresh time.
  [The current time: `clock.now`](10-configuration-and-time.md#the-current-time-clocknow) holds the same.
- **Keys and windows.** Each step's key is derived as "Calling" says, the
  step number and key generation included. A keyed step in doubt inside its
  provider's `window:` (less a margin, the smaller of a tenth of the window
  and one hour) ends the run retry-later, and the next attempt sends it again
  under the same key. It parks as `outcome_unknown` when it has no key, when
  its window would pass, or when the package says `replays_failures: true`
  and the provider answered 5xx. Only the package's `new_key_on:` answer
  makes the runtime send again under the next key generation by itself. The window rule holds for single calls too.
  A resumable single call with a store already available
  keeps only its operation, first dispatch time, key generation and runner
  generation in the step tables, with no request fingerprint or answer and
  no steps encryption setting. It keeps a fresh code clock and its existing
  provider key; host time bounds retries. A saved record cannot switch
  between encrypted replay and dispatch metadata: its saved mode disagrees
  with the new build's, so it stops as `diverged` before sending anything,
  with the problem kept for the operator. A route with no store keeps no
  durable history across independent requests.
- **One runner per record.** Routes claim the client's key before the
  action runs ([HTTP](07-http.md)). A delivery's lease carries a generation that every record
  write checks, so a runner whose lease lapsed stops before sending another
  step. The provider's "key in use" answer means wait: retried within the
  call's budget, then retry-later, never a failure. The provider's
  "different request" answer is `diverged`, never `misconfigured`.
- **Undo is code.** There is no built-in compensation. An undo is a step
  like any other: it needs a key, gets the same
  [warning](12-jobs-and-events.md#ending-for-good-after-a-step-took-effect),
  and a failure
  mapped as "already undone" (Stripe's `resource_missing` on a delete)
  counts as handled.
- **Ending.** The record is removed in the action's commit transaction,
  with the delivery's handled marker or the route's stored response. A
  record that ends any other way (failed, diverged, parked, or a route's
  key lapsing after 24 hours) becomes an operator item listing each step
  and its answer, with retry (`--not-done` to send the step in doubt under
  a new key once the operator has checked it did not happen) and abandon
  (end the action as failed, keeping the list of effects for tidying up by
  hand). It is kept at most 30 days, after which the answers are dropped
  and the step list stays.
- **Personal data.** Requests are kept only as fingerprints. Answers are
  encrypted with `application { steps: { encryption_key: } }`
  ([Background work](12-jobs-and-events.md)). Nothing links them to a person, so the
  personal-data report lists "provider answers for unfinished actions, at
  most 30 days", as it does for logs. A metric and a no-setup alert watch
  the number of unfinished records and the age of the oldest.
- **Deploys.** Each record keeps the build id it started under and a digest
  of its action's step shape (the operations on each path, package steps
  included). No deploy command is involved: a rerun under another build
  sees the different build id in the manifest, compares the step shape,
  and stops as `diverged` before sending anything if it changed. Code after
  the last recorded step, new steps after it, writes and failure mappings
  are not changes to the shape.
- **Run limits.** A run cut off with a record (a Workers limit, a deploy, a
  crash) resumes; only its step in doubt follows the window rule. The
  deadline warning sums the timeout times the attempts of every outside call
  on the longest path, a provider's operation and an `ai` call alike, against
  the route's `deadline:`. A single call is checked the same way.
- **Tests and tools.** Fakes keep keys as the provider does (the same key
  and request return the first answer; a different request returns the
  package's mismatch answer) and gain two scripted answers, `lost` (the
  provider acted and the answer never arrived) and `in_use`. `jadpo test`
  reruns every test that reaches a multi-step action with a crash at each
  step boundary (before sending, after sending but before recording, after
  recording) and checks that the end state and the fake's effects match the
  run without one; this is on by default. `jadpo dev` and
  `jadpo deliveries show` list each step as sent (with its key), answered,
  replayed or in doubt, and so does `jadpo watch`.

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

Calls without idempotency keys (GitHub, Twilio Messages, Postmark) stay
one per action. A receipt sent after a charge belongs in a subscriber of
the action's event, not as an unkeyed last step.

### How the compiler keeps these rules

`jadpo check` keeps these rules with these errors:
[`step.context`](../errors/step.context.md),
[`step.large_output`](../errors/step.large_output.md),
[`step.store_required`](../errors/step.store_required.md),
[`step.too_many`](../errors/step.too_many.md),
[`step.unkeyed`](../errors/step.unkeyed.md),
[`step.late_failure`](../errors/step.late_failure.md),
[`effect.call_in_loop`](../errors/effect.call_in_loop.md) and
[`route.calls_past_deadline`](../errors/route.calls_past_deadline.md). It
reads an operation's `large_output:`. A provider's `idempotency:`
`window:`, `replays_failures:` and `new_key_on:` are read into the plan,
and an operation's `changes:` marks a step. The provider call records,
replays and keys each step through the capability seam, whose exchange
writes a step before it is sent.

### Where else this is covered

- What an operator sees, and the metric and the alert on unfinished
  records: "What an operator sees" and "Several changing calls in one
  action" in [Background work](12-jobs-and-events.md). Each step's state
  shows under its request's or delivery's line in `jadpo dev`.
- `jadpo runs unfinished --build`: [Tools](14-tooling.md).
- The fakes and crash points: "Provider calls and capabilities in tests"
  in [Testing](13-testing.md).
- The choices behind these rules:
  [the design notes for Jobs and events](notes/12-jobs-and-events.md).

## Receiving from outside
<!-- topic: receiving-from-outside -->

A provider tells your app that something happened in one of two ways: it
sends a webhook, or it puts a message on a queue. Either way, the message
reaches your app as an event, and your subscribers handle it as they
handle your app's own events
([Subscribers](12-jobs-and-events.md#subscribers)). You don't write a
route for either.

### Webhooks as events

[Receive a webhook](../guides/17-receive-a-webhook.md) does the whole job, start to finish.

A webhook is a request a provider such as Stripe sends your app when
something happens there, such as a payment going through. The package
declares the provider's events and how it signs them, so your app only
gives the connection a webhook secret. With a secret set, Jadpo:

1. generates the route `POST /webhooks/<connection>` in the app's
   `webhooks` API ([Webhooks](07-http.md#webhooks)). You can change its
   path, but you can't switch it off;
2. checks the signature over the raw body, and refuses a timestamp more
   than five minutes old;
3. drops repeats, by the provider's event id;
4. writes each event to the app's outbox, the table that holds events
   until their subscribers run, so subscribers run after the transaction
   commits. The package marks whether each event is public, which decides
   whether your app's subscribers hear it.

Here is all of it for Acme Pay, a payments provider with no published package,
so the app describes it itself in `shared/providers/`. Each payment Acme Pay
announces becomes a `Payment` record.

The connection gets `webhooks: { secret: }`. Its name, `payments`, gives the
route `POST /webhooks/payments`.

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

`jadpo routes` lists the route as `generated webhook`, with `signature` as its
authentication. The body's `pence` becomes the event's field, and its `id`,
`type` and `created` are read from the places `webhooks:` names. Every other
member of the body is left out, as it is from a provider's answer to a call.

The signature schemes are built in:

- `SignatureScheme.stripe`;
- `SignatureScheme.standard_webhooks`, used by Svix and others;
- `SignatureScheme.hmac_sha256`, with the header that holds the signature
  named;
- basic authentication, for Postmark, which signs nothing;
- Twilio's HMAC-SHA1;
- AWS SNS's certificates.

Every event carries `occurred_at`, when the provider says it happened.
Providers can deliver events out of order. Your app handles that by
ignoring an event older than what it has stored, and a recipe shows how.

A package declares what its provider sends in `provider.jadpo`'s
`webhooks:` block. `check:` names the signature scheme
(`SignatureScheme.stripe`, `.standard_webhooks`, `.hmac_sha256` with
`header:`, `.basic`, `.twilio`, `.slack` or `.sns`). `event_id:`,
`event_type:` and `occurred_at:` say where in the body each of those is,
and `handshake:` names a [handshake](#handshakes) when the provider needs
one. Each event is a type in the package's `events/` folder, with its
`wire_name:` (the name the provider gives that kind of event) and
`occurred_at: Instant`. A connection gives `webhooks: { secret: }`. The
runtime answers the generated route and keeps the events in the outbox for
your subscribers. The details are under
[How webhooks are received](#how-webhooks-are-received) and
[Webhook replies, handshakes and further signature schemes](#webhook-replies-handshakes-and-further-signature-schemes).

### Webhooks that need a reply

Some providers wait for an answer in the webhook's own response: Twilio
waits for call instructions, and Slack for a message. For these, the
package's event names its reply type with `reply:`, a type in the
package's `types/` folder. The connection's `webhooks: { replies: { } }`
names the app's action that answers, keyed by the event's name in
lower_snake_case:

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

The action takes the event and returns the reply type. It runs inside the
webhook's request, once the signature is checked, and it can read and
write like any action. Its reply is sent as the package's JSON and kept
with the event's id, so a repeat of the same webhook gets the stored reply
and the action doesn't run again. A provider that takes its replies as
XML, as Twilio takes TwiML, says so in its package, and the reply is
written as XML instead ([Replies in XML](#replies-in-xml)).

An event that needs a reply isn't kept in the outbox, so no subscriber
hears it: subscribing to one is `subscriber.event_invalid`.

**What a reply may show.** The action runs as the system, with no tenant,
and its reply goes back to whoever sent the webhook. So
[Policy](09-policy.md#field-restrictions) treats the reply as an output to
`Access.public`: everything it carries, or that decided it, must be
something anyone at all may read. That includes whether records are
there, because the system can find every record. A reply that counts or
tests for records only the system may read is refused, and so is a
failure raised because a record is there or not. A failure is sent back
the same way as a reply, so it is held to the same rule. The details are
under
[Webhook replies, handshakes and further signature schemes](#webhook-replies-handshakes-and-further-signature-schemes).

Here Acme Voice signs its webhooks as Twilio does, over a form body, and
waits to be told what a caller hears:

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

A ringing call is answered `200` with
`{"spoken":"Thanks for calling.","hangUp":true}`. If Acme Voice sends the
same webhook again, it gets the same reply without the action running
again.

#### Replies in XML

Twilio waits for TwiML, an XML document of instructions, when a call
rings. A package whose provider takes its replies as XML says so in
`provider.jadpo`'s `webhooks:` with `reply_format: ReplyFormat.xml`.
The reply is then written as XML from the same type, and sent as
`text/xml`:

- **The reply type is the root element**, named by its own `wire_name:`
  (`"Response"` for TwiML), or by its name without one.
- **A field holding one value is an attribute**, named by its spelling:
  text, a number, `true` or `false`, or an enum whose variants carry no
  fields.
- **The field marked `wire: Wire.xml_text` is the element's text**: at
  most one in an element, and never beside child elements.
- **An object is a child element** named by its field's spelling. **An
  enum whose variants carry fields** is a child element named by the
  variant's spelling, and a variant without fields is an empty one.
- **A list is one child element per item**, named by the field's spelling
  (a single value as its text) or, for such an enum, by each variant's.
- **`none` is left out**, and the elements come in the order the fields
  are declared, so the reply's verbs run in the order the app lists them.

Every value is escaped, so nothing the app or a caller supplies can add an
element, and the reply never holds a document type or an entity.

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

Some providers check an address before they send to it: AWS SNS, Slack
and Microsoft Graph. The package names the handshake in `webhooks:`
(`handshake: WebhookHandshake.sns`, `.slack` or `.microsoft_graph`), and
the runtime answers it, so you write nothing for it. New handshakes come
with Jadpo releases.

- **SNS** sends a subscription confirmation, signed as its messages are
  and from the connection's topic. The runtime confirms it by visiting
  its address on AWS's SNS host.
- **Slack** sends a challenge, answered once its signature is checked
  (`SignatureScheme.slack`).
- **Microsoft Graph** sends a validation, which Graph doesn't sign. Its
  token is answered as plain text.

SNS's own messages are checked against the certificate the runtime
fetches from AWS's SNS host over HTTPS, never from a private address, and
keeps. A handshake signed in a way its provider doesn't sign is
`package.provider_invalid`. The details are under
[Webhook replies, handshakes and further signature schemes](#webhook-replies-handshakes-and-further-signature-schemes).

A package receiving an SNS topic's messages:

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
`Message` member holds JSON written as text, and is read as the JSON it
holds, so `event_type:` and the event's fields can reach inside it.

### Queues

A queue is the other way a provider can send your app messages. Your app
reads a queue directly, through the `receiving` capability, the inbound
twin of `publishing` ([Capabilities](#capabilities)). A queue names the
field that gives each message's type, the field that gives its id, and
the events it may carry. A queue that carries one kind of message lists
one event and no `type_at:`.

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

Each message becomes its event for your app's subscribers:

- The events come from another Jadpo app's generated package, or your
  app declares them, in a domain's `events/` or its own integration, each
  with its `wire_name:`. The queue's package or driver only knows how to
  fetch messages.
- A message is acknowledged only once the transaction that keeps its
  event, and hands it to the subscribers, has committed. Repeats are
  dropped by message id, which is stored in the database.
- A message whose type isn't listed is parked for an operator, never
  dropped. A message that keeps failing is left to the queue's
  dead-letter queue (a second queue that holds messages that couldn't be
  delivered) and parked. `jadpo deliveries` lists what is parked.

`receiving:` takes `type_at:`, `id_at:` and `events:`. An event of your
app's gives a `wire_name:`, and a package provides the capability in
`provides/receiving.jadpo`. An event a queue lists can't hold a `File`
(`type.batch_input`), since a message could then name any file. The details
are under [How queues are received](#how-queues-are-received).

**Which queues are packages.** The usual rule decides: a service reached
over an HTTP API is a package, and anything that needs its own protocol or
a platform binding is a built-in driver. So:

- Amazon SQS and Google Pub/Sub pull are packages. The SQS package makes
  its calls in AWS's JSON protocol, signed with AWS Signature Version 4.
- SNS and Pub/Sub push are webhooks, through a package with a handshake.
- Cloudflare Queues is a built-in driver on Workers, a binding whose
  consumer, or producer for a queue the app publishes to, is generated
  into the Wrangler configuration. From a native server it is a package,
  over its HTTP pull API. The driver is a
  connection with `driver: Driver.cloudflare_queues`, `queue:` and
  `dead_letter_queue:` ([The Cloudflare Queues driver](#the-cloudflare-queues-driver)).
- Kafka is a built-in driver, since it speaks its own protocol: a
  connection with `driver: Driver.kafka`, `brokers:`, `topic:` and
  `group:`, read through a consumer group on a native server and
  published to as well ([The Kafka driver](#the-kafka-driver)).
- A WebSocket a device or another server holds open is a built-in driver,
  a connection with `driver: Driver.websocket` and `address:`, received
  and published to from a native server
  ([The WebSocket driver](#the-websocket-driver)).
- An MQTT broker, which most devices in houses and buildings and their
  bridges publish to, is a built-in driver: a connection with `driver:
  Driver.mqtt`, `address:` and `client_id:`, whose `receiving:` and
  `publishing:` entries map MQTT topics to events under `topics:`, from a
  native server ([The MQTT driver](#the-mqtt-driver)).

### Senders with no package

A system that signs its webhooks but has no package gets your app's own
integration in `shared/providers/`, written in the package format, by
[the golden rule](#the-golden-rule). A partner your company has an
agreement with is a `Service`, calling an ordinary route with a service
key ([Service credentials](08-identity.md#service-credentials)).


## OAuth grants
<!-- topic: oauth-grants (was acting-for-each-user-oauth-grants, acting-for-a-user-at-another-service-oauth-grants) -->

Use a grant when your app acts at another service for each of its users
or organisations: a user's Google Calendar, an organisation's Xero, a
Slack workspace install. Each owner connects their own account, and your
app calls the service with that owner's permission.

Signing in proves to your app who a person is. A grant goes the other way:
your app acts at another service, with that owner's consent. It isn't a way
to sign in. Your app acting as an OAuth provider, for other apps to sign in
with, is a third, separate thing.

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

A connection's credential may be a grant owned by one of the app's
records. The owner is `User` or any entity, such as `Organisation`. The
grant belongs to that record, not to a session, so it outlives every
session and is used from subscribers and schedules, which run with no
caller. The provider's OAuth facts (its authorize, token and revoke
addresses) are `oauth:` in the package's `provider.jadpo`, and each
operation declares the scope it needs (`scope: "calendar.events"`).
Nothing is specific to one provider, and the connection's name is the
app's.

`credential: OAuthGrant { }` gives five keys, each once:

- `owner:`, the entity whose records connect, kept in a database;
- `client_id:`, the `Text` setting holding the id the provider registered
  the app as, and `client_secret:`, the secret setting holding its secret;
- `scopes:`, the scopes the consent page asks the owner for, at least one,
  each written as the provider spells it (a scope-token: printable
  characters other than a space, `"` and `\`);
- `return_to:`, the path on the app's own site the person comes back to.

The package's `oauth:` gives `authorize:`, where the browser asks the
owner's consent, `token:`, where a code is exchanged for tokens, and,
where the provider takes one, `revoke:`, each an HTTPS address. An
`authorize:` address may ask something of the provider in its own query,
such as Google's `access_type=offline` for a refresh token, and keeps it.
The provider sends each call's access token as a bearer token (RFC 6750),
so the package names `credential: CredentialScheme.bearer`, and every
operation it has names its `scope:`.

A user's calendar, connected to the app's own integration. `User`'s
`update: [id]` lets each user connect and disconnect only their own:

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

The app's API record lists the five routes the connection generates:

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
the app exchanges and revokes tokens there; the browser, not the app, goes
to its consent address.

### Connecting

Connecting is generated endpoints, not pages. A consent completes only
for the caller who started it:

1. `POST /connections/<name>/start`, called by the signed-in caller,
   returns the provider's consent address. It needs a signed-in caller, so
   `authentication: RouteAuthentication.none` isn't available on it. It
   stores the OAuth `state` on the server, against the caller and the
   browser session or API token they came with. A caller who came with
   the browser session's cookie is also given a binding cookie, which ties
   the start to that browser.
2. The provider sends the person back to the generated
   `GET /connections/<name>/callback`. It finds the `state`, so a consent
   completes only once.
   - A start made in a browser completes there, and only in a browser
     that brings the binding cookie back. The callback exchanges the code
     with PKCE, stores the grant, and redirects to the frontend's
     `return_to`, a path on the app's own site, with success or failure.
   - A start made with an API token, or any other credential, completes
     when that credential asks. The callback stores nothing: it redirects
     to `return_to?completion=<code>`, and the client posts the code to
     `POST /connections/<name>/complete` with the same credential. Only
     then is the code exchanged and the grant stored.

So a consent address that one person starts and another follows connects
nothing. The other person's browser has no binding cookie, and their
credential isn't the one that started it. All three routes appear in
`jadpo routes`, OpenAPI and the API record, marked generated
([Generated routes](07-http.md#generated-routes)), in the first API that
takes browser sessions, whose `origin:` the provider sends the person back
to.

In detail, following RFC 6749 and RFC 7636:

- **The start** takes `{ "owner": "<id>" }`, the record whose grant it is,
  and answers `{ "address": "<consent address>" }`. The address asks for
  `response_type=code`, the client's id, the callback as its
  `redirect_uri` (`<origin>/connections/<name>/callback`), the
  connection's scopes, a `state` of 32 random bytes and a PKCE challenge,
  `S256` of a verifier of 32 random bytes. The server keeps the start for
  ten minutes in `jadpo_grant_starts`: the `state` only as its digest, the
  owner, the caller, the browser session or API token they came with, and
  the verifier sealed as a grant's tokens are. The client's secret is
  never in the address.
- **The binding cookie** is `__Host-<cookie>_grant`, after the browser
  session's `cookie:` (`HttpOnly`, `Secure`, `SameSite=Lax` so it comes
  back with the provider's redirect, ten minutes). It holds 32 random
  bytes, which the server keeps only as their digest. A browser that
  already holds one keeps it, so two connections started there at once
  both complete.
- **The callback** takes the start by its `state`'s digest and its
  connection, once, whatever comes of it. It refuses a start that has
  expired, or whose browser session or API token has since ended, and a
  browser's start that comes back without its binding cookie. For a
  browser's start it exchanges the code at `token:`, once, with the
  verifier, the client authenticating with HTTP Basic (RFC 6749 §2.3.1),
  and keeps the bearer token it answers with, its refresh token, when its
  access token expires and the scopes it granted. Connecting again
  replaces the owner's grant, keeping its refresh token when the provider
  gives no new one.
- **For any other start** the callback exchanges nothing. It keeps the
  provider's code and the verifier, both sealed, in
  `jadpo_grant_completions` under a completion code of 32 random bytes,
  kept only as its digest, which works once, for five minutes.
- **The completion** takes `{ "completion": "<code>" }` from a signed-in
  caller and takes the completion by its code's digest, once, whatever
  comes of it. When the caller started it, with the same browser session
  or API token, it exchanges the code and keeps the grant as the callback
  does for a browser, and answers `204`. Anything else is `403
  grant_failed`, and keeps nothing: an unknown, used or expired code, one
  posted by another caller or with another of the caller's tokens, or a
  code the provider refuses or can't be reached about.
- **The callback redirects** to `return_to` once a browser's grant is
  kept, and to `return_to?completion=<code>` for any other start. It
  redirects to `return_to?error=grant_declined` when the owner said no at
  the provider, `?error=grant_other_browser` when a browser's start came
  back without its binding cookie, and `?error=grant_failed` for anything
  else: an unknown, used or expired consent, a refused code or a provider
  that couldn't be reached. The redirect sends no `Referer` on, since the
  callback's address holds the code.

### Where grants are kept

The runtime holds grants, as it holds sessions, in a `jadpo_grants`
system table in the owner entity's store, so grants need a database.
Their tokens are encrypted with
`application { grants: { encryption_key: config.grant_encryption_key } }`,
a `SigningKey` setting. That key is a secret, rotated as a `signing_key:`
is: the current value encrypts, and its `_PREVIOUS` value is still read
([Signing keys](10-configuration-and-time.md#signing-keys)).
`encryption_key:` is one of the places in `application { }` a secret may be
read ([Secrets](10-configuration-and-time.md#secrets)). No code can read a
grant. Each token is bound to its connection, its owner and its column, so
one copied to another row opens for no one. A connection whose credential
is a grant needs the key, `connection.key_missing` without it, and the
browser session's `origin:`.

### Calling with a grant

Every call names whose grant it uses: `on_behalf_of: owner_id`, an id of the owner's entity that the action has loaded or been given. The caller of the
route need not be the owner: a scheduled job acting for an organisation
names the organisation. `grant_missing` and `grant_revoked` are conditions
the call raises, which its `attempt` maps to the app's own failures, of
whatever kind suits; one the call doesn't map is a fault naming it.

Here a team connects its calendar, and a schedule books the platform
team's stand-up there each morning, through the team's grant:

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

Tokens are renewed for you. An access token that expires within a
minute is renewed with the grant's refresh token before the call is made
(RFC 6749 §6), and so is one the provider refuses with `401` (RFC 6750
§3.1), once, the call then sent again, which is safe since a refused call
did nothing. Renewing holds the grant's row while the token address
answers, so calls that race renew it once: each waits, and one that finds
it renewed uses the new token. The new tokens replace the old in that same
transaction, a rotated refresh token kept and one the provider doesn't
rotate left as it was.

The grant can act no longer when its token address refuses its refresh
token (`invalid_grant`), when its access token has expired with nothing to
renew it, and when the provider refuses a call again once its token is
new. Then the grant is deleted, revoked at the provider where the package
gives `revoke:`, and a `GrantRevoked` event published with it, so the app
can ask the owner to connect again; the call fails `grant_revoked`, and
later calls `grant_missing`.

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

A grant's token is sent only to its connection's own address, as the
call's request is made, and never followed through a redirect. It is
never in a log, a trace, `jadpo watch`, an error or a test's `.requests`.

Scopes are checked when you compile: calling an operation whose scope the
connection doesn't request is an error
([`connection.scope_not_requested`](../errors/connection.scope_not_requested.md)),
and so is a call through the connection that doesn't name its owner
([`connection.on_behalf_of_missing`](../errors/connection.on_behalf_of_missing.md)).

### Who may connect

[Policy](09-policy.md) decides who may connect for an owner. Connecting
and disconnecting need the `update` grant on the owner's record. So a user
connects their own account, and an organisation's grant needs whatever lets
the caller update the organisation. Grants bring in no new kind of
permission, and the start route checks this before it answers: `403
not_permitted` when the caller may not update the record, or there is none.

### Disconnecting

The generated `POST /connections/<name>/disconnect`, and its operation,
`calendar.disconnect(on_behalf_of: owner_id)` in an action, disconnect a
grant, revoking it at the provider when the package declares how. A grant
follows its owner's record: deleting the record, or erasing a person or a
record ([Erasure](15-personal-data.md#erasure)), deletes and revokes its
grants, so no sealed token outlives the record it belongs to.

The route takes `{ "owner": "<id>" }`, as the start does, and answers
`204` whether there was a grant or not. The grant is deleted, and where the
package gives `revoke:` it moves in the same transaction to
`jadpo_grant_revocations`, still sealed, and is revoked at once (RFC 7009):
its refresh token where it has one, which revokes its access tokens too,
else its access token. A revocation the provider doesn't take is sent again
by the tick, waiting longer each time, up to six hours, and given up after
twenty tries, its tokens deleted with it. An erasure deletes the grants of
every record it deletes in its own statement and moves them to the same
table, so they are revoked once it commits. The operation does the same in
the action's transaction, and the tick revokes the grant once it commits.

Any deletion of the owner's record does the same in its own statement: a
`delete` in an action, a record its retention or its lifecycle's `purge:`
removes, and a record a cascade reaches from one of those, however deep.
Deleting an organisation whose teams cascade with it ends the
organisation's grants and every team's. A lifecycle's `delete` transition
keeps the record, and its grants with it, until the record is purged.

### Whether an owner is connected

Each grant connection generates
`GET /connections/<name>/status?owner=<id>` beside its other routes, so
the frontend can show "Connected" or a button to connect. It needs a
signed-in caller and answers with the owner's grant, never its tokens:

```json
{ "connected": true, "scopes": ["calendar.events"], "connected_at": "2026-10-19T09:00:00Z" }
```

- `connected` says whether the owner has a grant on the connection;
- `scopes` are the scopes the provider granted, in its order;
- `connected_at` is when the owner last consented, the consent those
  scopes come from.

An owner with no grant answers `200` too, `connected: false` with no
scopes and `connected_at: null`, since not being connected is an ordinary
answer. The route reads under the owner's `read` grant: a caller who may
not read the owner's record, or an owner that isn't there, is `403
not_permitted` alike, as the start's and the disconnection's `update` are.
Nothing in the answer comes from a token, so neither a token nor anything
worked out from one, such as when it expires, reaches the frontend.

### In development and tests

Calls are faked by default. `jadpo dev grants add <connection> --owner <id>`
makes a fake grant in the database `jadpo dev` serves
([Fake OAuth grants](17-debugging-and-review.md#fake-oauth-grants)), and a
test gives its fixtures' records grants with `grants:`
([OAuth grants in tests](13-testing.md#oauth-grants-in-tests)). A fake grant acts
only with faked calls.

### Later

Each of these comes when an app needs it: several accounts per owner,
scopes added after connecting, provider notifications per grant, and
GitHub App installation tokens (a credential scheme in the runtime).

> Walking a provider's list through a grant with `batches.each` isn't built
> yet, and nor is acting as an OAuth provider
> ([What is built](#what-is-built)).

## Packages from other Jadpo apps
<!-- topic: packages-from-other-jadpo-apps -->

Your app can call another Jadpo app's API, and hear the events it
publishes, through a package made from that app's OpenAPI document,
exactly, with nothing to correct by hand.

### What the document carries

Jadpo's OpenAPI documents carry `x-jadpo` fields that say what plain
OpenAPI can't: `x-jadpo-changes` (the operation changes something),
`x-jadpo-idempotency`, `x-jadpo-failure` (each failure's `code` and
`kind`), `x-jadpo-constraints` and `x-jadpo-events`, the events the app
publishes and how it signs them ([OpenAPI](07-http.md#openapi)). Other
tools ignore them. Every API serves its document at
`<prefix>/openapi.json` by default.

The OpenAPI importer uses these fields whenever it finds them, so
importing a Jadpo app's document gives an exact package that needs no
corrections or recordings. A provider that isn't a Jadpo app is imported
from its plain OpenAPI. There is one importer and one package format.

### Getting the package

`jadpo package add` makes it in one step, from the app's folder or from
the address its API is called at:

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

- **In one repository**, `jadpo package add ../depot` reads the API
  of the app in that folder as its code stands, the document its `jadpo
  check` would write to `build/openapi/`, and writes nothing there. The
  app has to check cleanly. An app with several APIs is given `--api
  <name>`.
- **From its address**, `jadpo package add https://api.depot.example`
  reads `<address>/openapi.json`, where every API serves its document,
  or the address itself when it ends in `.json`. It is fetched once, over
  HTTPS, or HTTP only to this machine, never following a redirect, and at
  most 8 MB. A document needs its API's sign-in, so a service key the
  other app issued ([Service credentials](08-identity.md#service-credentials))
  is given in `JADPO_PACKAGE_KEY`, and sent as `Authorization: Bearer`.
  What comes back is read only as JSON, and only as a Jadpo
  application's document.
- **Across repositories**, the other app's package can also come from
  git, like any private package.
- **For another company's API**, download the document it serves and
  import it with `jadpo package import openapi`, as the app's own
  integration, where what plain OpenAPI leaves out can be corrected. `jadpo
  package add` refuses a document without `x-jadpo` fields
  (`cli.package_arguments`), since an installed package can't be
  corrected.

The package is named after the document's title, the app's name, and
`v1`: `Depot.v1`, or what `--as Parcels.v1` gives. It is version 1.0.0,
and it is verified, installed in `packages/<name>/<version>/` and locked
as any package is ([Installing safely](#installing-safely)), its lock
line's source `app` and the folder or address as given:
`package Depot.v1 version 1.0.0 app ../depot digest sha256:…`.
It is `Licence.proprietary`, which a package made from another app may
be, as one from git may. Its fields carry no personal-data labels, which
only the other app could give, so they count as ones that may hold
personal data, as any installed package's unlabelled fields do
([What a package sends](15-personal-data.md#what-a-package-sends)). A
folder or address that can't be read, an app that doesn't check and an
app with no routes are `install.fetch_failed`.

### Receiving its events

The package carries the events the other app publishes, and how it signs
them, so your app hears them as it hears any provider's webhooks
([Webhooks as events](#webhooks-as-events)). Here a shop hears each
parcel the depot of [Publishing events outward](12-jobs-and-events.md#publishing-events-outward)
ships. The shop gives the connection a webhook secret, which the depot's
`publishing:` connection holds too, and the depot posts to the shop's
`POST /webhooks/depot`.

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

`jadpo package add` wrote the provider's `webhooks:` from the document's
`x-jadpo-events`: the depot signs as Standard Webhooks do, and each body
it posts, `{"id": …, "type": "parcel.shipped", "data": {…}}`, gives the
event's id and type.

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

Each event is a `public` type in the package's `events/` folder, named
after its payload's schema, with the type the depot names it by outside
as its `wire_name:`. A package's event is read from the body's root, so
the payload is its `data` field, a type of its own, `<Event>Data`.
Its `occurred_at` is the time the depot signed it, since the body gives
none.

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

The result is an ordinary installed provider package in
`packages/<name>/<version>/`. It has no fixed host, so the connection
gives `host:`, and its credential is a service key
([Service credentials](08-identity.md#service-credentials)):

```jadpo fragment
// app.jadpo
orders: {
    package: Orders.v1
    domains: [fulfilment]
    host: config.orders_url
    credential: config.orders_service_key
}
```

At runtime the two apps meet only over HTTP, and the called app can't
tell what made the call.

### When the other app changes

An additive change to the other API makes the package again as a minor
version through `jadpo package update`, and `jadpo check` says when yours
is out of date. A breaking change, which already needs an acceptance in
the other app ([The public API record](07-http.md#the-public-api-record)),
becomes a new major version, installed side by side while callers move.
In one repository, `jadpo check` in the called app also names each call
of the other apps that a change breaks, before it merges.

The shop calls the depot through its package, as it calls any provider:

`domains/orders/actions/send_parcel.jadpo`:

```jadpo check project=app-events file=domains/orders/actions/send_parcel.jadpo
use app { depot }
use packages/depot

/// Asks the depot to ship a parcel.
action send_parcel(request: Depot.ShipRequest) -> Unit {
    depot.parcels.create(request)
}
```

`jadpo package update depot` reads the depot's API again, from the
folder or address its lock line names, and makes the package again. How
the API changed since the package was made decides the version, judged as
the depot's own `jadpo check` judges it
([Breaking changes](07-http.md#breaking-changes)):

- **Nothing changed:** the package is up to date.
- **An additive change**, such as a new route or a field callers may leave
  out, is the next minor version, `1.1.0`, in place of the one installed.
  A change to descriptions alone is the next patch.
- **A breaking change**, which already needs an acceptance in the depot,
  is a new major version, `Depot.v2` at `2.0.0`, installed beside
  `Depot.v1` from the same source while callers move
  ([Two versions side by side](#two-versions-side-by-side-lazy-loading-and-the-package-cache)).

Here the depot's `ShipRequest` gains a field callers must send:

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

While both are held, every name through the package carries its version
(`Depot.v2.ShipRequest`). Point the connection's `package:` at
`Depot.v2`, move each call, then `jadpo package remove Depot.v1`. `update
--plan` shows the same and changes nothing. An app with several APIs that
the lock names none of is given `--api <name>`.

`jadpo check` says when a package made from another app's folder is out
of date, as an alert, since what was installed still compiles:

```text
▲ alert  `Depot.v1` 1.0.0 is out of date: `../depot`'s API has changed
  since it was made, and `jadpo package update depot` makes it again
```

It compares the document the other app's code gives now, when that app
checks, with the one the package was made from. A package made from an
address isn't compared, since `jadpo check` never goes online, and an
older major version held beside a newer one is meant to be behind.

**In one repository**, `jadpo check` in the called app reads the other
apps' locks and reports which of their calls a change breaks, before it
merges. For each package another app in the same git repository made
from this app's folder that is out of date, it compares that package with
the one the API makes now, and names each call the change breaks
([`install.call_broken`](../errors/install.call_broken.md)). The depot's
check, beside the acceptance its breaking change needs:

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

Making the shop's package again in the same change, and moving its call,
clears it: a package made from the API as it is now has nothing broken.
Only calls are named; a subscriber to an event whose payload breaks finds
it when its package is made again.


## Capabilities
<!-- topic: capabilities -->

A **capability** is a job Jadpo does itself, such as storing files or
sending email, done through a connection you choose. Your code uses the
capability's one API, never the provider's, so changing provider changes
`app.jadpo` and never your domain code.

Email is one. `email:` in `app.jadpo` names the connection that sends it, here
the SMTP driver built into Jadpo, and `events:` names the database that holds an
email until it has gone. Your code declares a type built on the built-in
`EmailMessage` and emits it, and never names the mail server.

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

Its templates sit beside it and take its name, and its entry in the language
file is its subject line.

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

A capability exists only for a job Jadpo performs itself, and it covers
that job whole. Jadpo owns the list. Every connection that fills a
capability does all of it, so there are no optional parts and partial
support can't arise.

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

This table is the whole design. Built so far: `database` on PostgreSQL, `cache`
on Redis and in memory, `email`, `receiving`, `schedules`, `ai`, `files` on the
disk and S3, `search`, `documents` through a hosted API's package,
`bot_check` through a package, and `publishing` through `Driver.webhook`,
Kafka, Cloudflare Queues and a package.
The others aren't built yet ([What is built](#what-is-built)).

Some things are not capabilities:

- **Event delivery** stays inside the runtime, from the outbox in the main
  store, so logs and traces stay in one place and no queue service is
  needed.
- **Telemetry** has its own section in `application { }` and one
  protocol, OpenTelemetry ([Telemetry](16-built-in-services.md#telemetry)).
- **Feature flags, rate limits, sessions and idempotency keys** each name
  a store.
- **Checking a code against a licensed list**, such as IATA's airports or
  Vocalink's sort codes, which Jadpo doesn't ship: a library package that
  ships the list does it, with a function taking the standard type
  ([Checking a code against its list](19-standard-library.md#checking-a-code-against-its-list)).
- **SMS**, because nothing in the language sends SMS. Twilio is a
  package, and its text is still typed against translations. `sms` comes
  back as a capability if SMS sign-in codes are built.

### One `connections:` block

Every connection is an entry in one `connections:` block, and each entry
is a built-in driver or a package. Where a connection is used says which
capability it serves. One connection is one resource, such as a bucket or
a queue, not one vendor account, as Cloudflare's own bindings are.

- Entities, caches and `File` fields name a connection with `store:`.
- `email:`, `publishing:`, `receiving:`, `documents:` and `bot_check:`
  name one in `application { }`.
- `search:` names a search engine's connection, and PostgreSQL when it's
  left out.
- Schedules use the target's own tick unless told otherwise.

Using a connection for a capability its package doesn't provide is a
compile error.

The same email through a mail package changes only `app.jadpo` and its settings.
Jadpo's only mail package is Resend's, so this one, for Postmark, is a package
you would write yourself:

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

Everything specific to one provider is the package's own operations,
called from an action or subscriber in a domain the connection lists, as
payments are. Examples are hosted templates with variables
(`postmark.email.send_with_template(...)`), suppression lists and the
provider's own campaign sends. One connection serves both: `email:` uses it, and the
listed domains call it.

Bounces and complaints are the package's own webhook events
(`Postmark.BounceWebhook`), so moving to another provider means rewriting
the subscribers that read them. They become part of the capability only
when a built-in feature uses them.

Mail sent through a hosted template gives up the dev inbox entry, the
health score and the automatic template check. An app can add a contract
case to check it instead.

### How a package provides a capability

A file `provides/<capability>.jadpo`, found by its name, maps each
standard operation of the capability onto one of the package's
operations:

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

- **Mappings stay data**: field paths, literals, lists, nested blocks,
  enum tables, and `each:` with `as:` to map a list element by element,
  the current element named `item`. A mapping has no expressions or
  calls. Any computing is done in the package's decoders and encoders.
  The compiler checks both sides of a mapping, and a call or expression
  anywhere in one is `package.provider_invalid`.
- **Only Jadpo's capabilities.** `provide` names one of the capabilities
  in the table above that a package may fill. One that isn't a
  capability, or `database`, `cache` or `schedules`, which only Jadpo's
  own drivers fill, is `package.provider_invalid`. A mapping for a
  capability whose mapping isn't read yet (`files`, `scanning`) is
  `toolchain.not_built_yet`.
- **Email attachments are part of the capability.** A `File` field on an
  `EmailMessage` is an attachment. It is read from its store when the
  message is sent, and checked against the mapping's
  `limits: { attachments: }`, the total size the provider accepts. A
  provider that can't send attachments stays a package, but can't be the
  email connection.
- **The records a mail provider needs.** `domain:` in `provide email`
  declares what the provider needs in the sending domain's DNS, so
  `jadpo email check-domain` checks those and names the record to add
  ([`jadpo email check-domain`](16-built-in-services.md#jadpo-email-check-domain)):
  `spf: { at: include: }`, the SPF record at `at:` under the domain, or
  the domain itself, and the provider's include; `dkim: { selectors:
  cname: }`, the selectors it signs with and, when it keeps the keys, the
  name each selector's `CNAME` points to; and `return_path: { at: }`
  with `mx:` or `cname:`, where its bounces go. Names are text, `at:` the
  labels before the domain (`"send"` is `send.<domain>`); in a selector
  and a name a record points to, `*` stands for what differs by account
  or region, as Postmark's `*pm` selectors and Resend's
  `feedback-smtp.*.amazonses.com` do. Each part may be left out; a
  package with no `domain:` gets the generic checks. Anything else, or a
  name that isn't one, is `package.provider_invalid`.
- **Emails without an idempotency key.** Postmark, SES, SendGrid and
  Mailgun take no idempotency key, so an email whose sending ends in
  `outcome_unknown` is parked rather than sent again
  ([Delivery: at least once, safe to repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)).
- **Two kinds of mail.** Bulk mail goes through `email: { bulk: }`'s own
  connection, which a package fills only when its mapping gives the
  unsubscribe headers ([Bulk mail](16-built-in-services.md#bulk-mail)).
- **Image variants**, once built, are made by the runtime over any store,
  so `files` stays whole. Media services such as Cloudinary and Uploadcare
  stay ordinary packages, since they can't do the whole `files` job.

For `email` ([Email](16-built-in-services.md#email)),
`provides/email.jadpo` is read and checked against the package's
operation and settings (`package.provider_invalid`). Its `input:` keys
are the operation's input field names, as `provide receiving`'s are, with
the wire names coming from the types rather than written out as the
example above writes them. `email:` may name the connection, which then
needs no `domains:`. Each delivery calls the mapped operation with the
rendered message, and its failures are mapped onto `EmailFailure`'s. The
Resend package (Resend's `POST /emails`) is the second email connection
beside SMTP: moving between them changes `app.jadpo` and its settings
only.

For `publishing`, `provides/publishing.jadpo` maps `publish:` onto one
of the package's operations, giving its fields parts of the event
([How queues are received](#how-queues-are-received)).

For `documents`, `provides/documents.jadpo` maps the capability's one
operation, `pdf:`, onto an operation that changes nothing at the
provider (`changes: false`, or `idempotent: true`). Its `input:` gives
the document's HTML as `document.html`, and `pdf:` names the `Bytes`
field of the answer that holds the PDF, Base64 in its JSON:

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

A provider whose answer is the PDF itself, as Gotenberg's is, maps an
operation whose `output:` is `Bytes`, read whole
([An answer read whole](#an-answer-read-whole)), with `pdf: response`;
`document.html` given to a `Bytes` field is its UTF-8, which a body of
parts sends as a file ([Gotenberg's package](#running-a-service-in-a-container)).
`documents: { connection: }` names the connection, which then needs no
`domains:`, and `documents.pdf` renders through it
([PDFs](16-built-in-services.md#pdfs)).

### Erasing a person at a provider

When a person is erased, a provider that holds their data has to erase
it too. This isn't a capability mapping:

1. The package declares its erasure operation in `provider.jadpo`:
   `erasure: { call: customers.delete  by: CustomerId }`.
2. The connection names the app's field that holds the provider's key for
   the person: `erasure: { key: User.stripe_customer_id }`.
3. Jadpo copies each key into the erasure event, and the app erases the
   person in one transaction.
4. After commit, a generated subscriber calls each provider, retried
   until the provider confirms.

The erasure-completed email ([Erasure](15-personal-data.md#erasure)) goes
only once every provider has confirmed. A delivery that gives up is
parked for an operator and shown, never left quietly incomplete. A copied
key that is personal data, such as an email address, stays only in the
outbox until it is delivered, and is listed in the personal-data report.

A connection that receives personal data but can't erase it is a compile
error, unless an acceptance ([Acceptances](18-records-and-manifest.md#acceptances)),
`ErasureNotPossible`, states why the data stays, such as tax records. It
is listed in the personal-data report. The app may add its own
`PersonErased` subscribers.

> Both declarations, the acceptance and the calls are built.

### In development

In `jadpo dev` nothing leaves the machine: published events go to a log
in the dev console, search goes to PostgreSQL whatever production uses,
and the cache runs in memory. Where the other connections go in
`jadpo dev`, in tests and on each target is the table in
[How packages, connections, capabilities and services fit together](#how-packages-connections-capabilities-and-services-fit-together).

### Reports

- The manifest records each connection's capabilities, hosts, services
  and targets.
- The network report labels each host with its connection and
  capability.
- The personal-data report lists the connections that receive marked
  fields ([Where personal data goes](15-personal-data.md#where-personal-data-goes)),
  which of them can erase, and the acceptances for those that can't. Which
  can erase is read from each package's and connection's `erasure:`.

### Targets

A target is where a deployable runs, natively or on Cloudflare Workers.
Each driver and package says which targets it runs on, and `jadpo check`
refuses a deployable that uses one elsewhere, naming what to use instead.

- A package that calls an HTTP API runs on every target, and so does
  `Driver.webhook`, which publishes events outward.
- A service run by Jadpo, once built, runs only beside a native deployable, so
  on Workers its connection gives `host:`.
- Cloudflare Workers can open TCP sockets but block port 25, so SMTP
  works there only on port 587.
- Workers has no timer of its own, so its schedule tick is Cloudflare
  cron.
- R2 and Queues bindings exist only on Workers.
- The disk driver and an in-memory cache don't run on Workers.
- A Matter connection runs natively only, since a Worker can't reach the
  devices' network ([Matter devices](#matter-devices)).

A deployable ([Declared deployables](14-tooling.md#declared-deployables))
that declares a target is refused each connection it reaches whose driver
that target can't run, with `deployable.target_unsupported` naming what
to use instead. On Workers that is the disk, a cache in memory, which
every deployable reaches since its writes clear the caches, and SMTP on
port 25, and a Matter connection. Natively it is a Cloudflare queue, which a
deployable reaches when it runs `Trigger.subscribers`, where the queues
`receiving:` reads are received.

What a deployable reaches is followed from the routes of the APIs it
serves and the background work it runs, through everything they call. An
app that declares no deployables, and a deployable with no `target:`,
have no target, so nothing is refused for them.


### Choosing a provider when deploying

An app that other people deploy, such as an open-source product run by
many operators, declares every connection it supports, and a setting
picks one when the app starts:

```jadpo fragment
// app.jadpo
email: {
    connection: config.mail_provider
    from: config.mail_sender
}
```

Every candidate connection is compiled, checked and reported, and one
that isn't chosen needs no credential. Sending different messages through
different connections, and falling back to a second provider, come later,
and only when an app asks for them.

> Choosing a provider when deploying isn't built yet. It is built when
> the first app that other people run needs it.


## Proving a package works
<!-- topic: proving-a-package-works -->

Each capability has a conformance suite, a set of checks any package
filling it must pass. `jadpo package conform <package> <capability>` runs
it against the provider's sandbox or an emulator. The registry lists a
package for a capability only with a passing run pinned to the package's
digest, and the app's own integrations run the suite in scheduled CI.
Tests use one fake per capability, whatever the provider: `email.sent`
for email, `published` for publishing.

`jadpo package conform <package> <capability>` runs the suite in an app,
in a scratch app of its own holding the package as the app installed it,
so each case goes through the package's mapping, its request, the package
driver's HTTP and its own types, as the app's sending or receiving does.
By default it runs against the package's recordings and a local fake on
this machine's loopback address, and nothing leaves the machine: every
request goes to the fake, so a package with fixed `hosts:` runs the same
as one whose connection gives `host:`. With `--live` it runs against the
provider's API through the app's own connection, and it is refused
(`conform.refused`) when there is no connection or its credential or
address isn't set. A case that fails is `conform.failed`.

- **`ai`** has six cases ([The conformance suite](21-ai.md#the-conformance-suite)).
- **`email`** has four. A *message*, its parts sent where `input:` maps
  them and the provider's id read where `receipt:` says; *text only*, a
  message with no HTML sent with the part left out; an *attachment*, one
  file's name and bytes sent; and a *rejection*, each failure `failures:`
  maps answered as the provider refuses it and read as its
  `EmailFailure`. The live run sends through the connection the app's
  `email:` names, to the app's own sender address, so no one else gets
  mail; it is refused when `email:` names another connection. A provider
  can't be made to reject on request, so the live run skips the
  rejection.
- **`receiving`** has three. A batch of two *messages*, each body and
  handle read where the mapping says; an *empty queue*, an answer with no
  messages read as none; and *acknowledge*, a message acknowledged with
  its handle sent. `receiving` has no live run: it would take the app's
  own messages off its queue (`conform.refused`).
- **`publishing`** has three: *message*, its message sent where `input:`
  maps it; *unavailable*, a `503` tried again; and *refusal*, each
  declared failure read as itself. It has no live run, which would put a
  message on the app's own queue.
- **`search`** has four: *keep*, *search* (two ids read, best first),
  *no hits* and *remove*. It has no live run, which would fill the app's
  own index.
- **`bot_check`** has four: *pass*, a token sent where `input:` maps it
  and the verdict read as a pass; *fail*, a verdict that doesn't pass;
  *low score*, a pass scoring under the threshold read as a fail, skipped
  for a package that reads no score; and *unavailable*, a `503` read as a
  provider that can't be reached, which refuses the request. It has no
  live run, since a token comes only from the provider's widget in a
  person's browser.
- **`documents`** has two: *render*, a document's HTML sent where
  `input:` maps it and the PDF read where `pdf:` says; and
  *unavailable*, a `503` read as `unavailable`, so the subscriber's
  delivery tries again. The live run renders one document through the
  connection the app's `documents:` names, which keeps nothing and sends
  no one anything; it is refused when `documents:` names another
  connection, and skips *unavailable*.

**The run a release shows.** `jadpo package check` and the
[verifier](#the-verifier) run the suite of each capability a package fills,
as `jadpo package conform` runs it against its recordings and a local fake,
in the pass that runs the package's code. The release's facts say how each
ran, `conformance  email: conforms, 4 passed`, and the verifier's answer
holds each run with the release's digest, so a run speaks only for the
files it ran against. A suite that fails refuses nothing: the release can
be published, and the registry leaves it out of that capability's listing.

> The suites of `ai`, `email`, `receiving`, `search`, `publishing`,
> `documents` and `bot_check` are built, and so is the run a release shows,
> pinned to its digest; the registry's listing reads it from the
> verifier's answer. So is the app's own integrations' run of the suite
> against the provider, which the contract run takes through `--live`
> ([Tests and fakes](#tests-and-fakes)). Another capability's suite comes
> with its mapping.

## Provider calls in development
<!-- topic: provider-calls-in-development -->

In `jadpo dev`, every call to a provider is faked by default, so nothing
leaves your machine and you need no credential. You let chosen calls
through to the provider's sandbox when you want real answers, and never
to the live service.

### Faked answers

A faked call is answered, in this order, by:

1. what `jadpo calls script` set for it (below);
2. the operation's recording, when the package keeps one, its
   placeholders filled with generated values of the right types (logged
   as `recording`);
3. the operation's generated default, a valid value of its output type
   ([Tests and fakes](#tests-and-fakes)).

A provider connection's setting that nothing gives (its credential,
environment or address) gets a stand-in value, so the app starts with no
credential set.

### Letting calls through to the sandbox

Name the operations or whole resources that go to the provider's sandbox
in `development: { sandbox: }` on the connection, where review and agents
see it. Each name is an operation, `resource.operation`, or a whole
resource, and is checked against the package
(`connection.value_invalid`):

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

The named calls go to the sandbox once the sandbox credential is set in
`.env.local`. Until then the connection stays faked, and `jadpo dev`
prints one line naming the setting to set. Only the credential is per
developer; everything else about where calls go is in `app.jadpo`.

A connection whose environment is `live` stops `jadpo dev` starting, or
a save reloading, with `cli.dev_start_failed`. Calls never go to the live
service from `jadpo dev`.

`--sandbox` and `--fake` on `jadpo dev` change one session only, and
nothing about them is kept: `--sandbox couriers.pickups.create` (or a
resource) lets a call through, and `--fake couriers` fakes a connection.

### Scripting the next answer

`jadpo calls script <operation> <failure>` sets the next answer for an
operation, as a test's `fakes:` does
([Fakes for integrations](13-testing.md#fakes-for-integrations)), so an
agent can walk a failure path by hand. Fakes keep no state: a flow that
creates an object and then reads it either lets both calls through or
scripts the read.

### The call log

Every call is logged, faked or real, with its connection, operation,
inputs and answer in full (in development only, and never a secret), its
source (`recording`, `generated`, `scripted`, `sandbox` or `service`, a
service Jadpo runs), attempts,
duration and request id. Read it with `jadpo calls` (`--connection`,
`--operation`, `--request`), `jadpo calls show <id>`, `jadpo trace` and
`--json`. Calls are kept with the last 500 timelines in `build/dev/`,
never committed. [Debugging](17-debugging-and-review.md)
otherwise hashes the text it shows; call payloads in development are the
one exception. Production keeps telemetry spans with no values
([Telemetry](16-built-in-services.md#telemetry)).

Each request's line in `jadpo dev` lists its calls:

```text
jadpo dev, started 07:34:33
listening on http://localhost:3918
    routes     2 routes
    settings   2 checked
    providers  couriers faked
serving: saves reload, press ctrl-c to quit
req_58d4  POST /pickups                      201   9 ms   127.0.0.1
  └─ couriers.pickups.create · generated · answered
req_9588  POST /pickups                      409 pickup_slot_gone   1 ms   127.0.0.1
  └─ couriers.pickups.create · scripted · slot_taken
```

How each part works is under
[Fakes and the development call log](#fakes-and-the-development-call-log).

> The call log keeps the last 500 calls, and `jadpo trace <request>`
> shows each beside the request's queries.

## What a provider description costs your build
<!-- topic: compile-time -->

A provider's description doesn't slow your build, however large it is,
because the compiler never reads it. Descriptions are large, by the
`Content-Length` of the raw files:

| File | Size |
|---|---|
| Stripe `openapi/spec3.json` | 8.3 MB |
| AWS S3 Smithy model | 3.0 MB |
| AWS EC2 Smithy model | 6.7 MB |

AWS publishes about 400 such models, one per service. Parsing 8 MB takes
milliseconds. The cost is resolving, checking and generating thousands of
schemas on every build and every keystroke.

So an importer reads a description once, and writes the package. On a
build, the compiler reads each package's index and `provider.jadpo`,
finds each resource the app calls by its file name, and loads only those.
It caches the check per package digest, so an unchanged package costs
nothing after the first build. An app using S3 and SES loads one driver
connection, one small package and a handful of files from it.

## Tests and fakes
<!-- topic: tests-and-fakes -->

In `jadpo test`, every package has a generated fake, so tests never call
a provider. An operation answers with a valid default built from its
output type. A test scripts a response or a failure for one call with
`fakes:` ([Fakes for integrations](13-testing.md#fakes-for-integrations)),
and the test host puts one fake in every provider connection's place,
answering each operation's scripted answers in order:

```jadpo fragment
test "a taken slot is reported" {
    fakes: {
        couriers.bookings.create: [slot_taken]
    }
    ...
}
```

Responses still pass through the real retries, decoding and mapping, and
package actions run for real over the faked operations.

The compiler checks every scripted response against the package's types,
so a fake can't return a shape the provider never would. Tests script the
clean type, never the shape on the wire. Fakes keep idempotency keys as
the provider does, and accept `lost` and `in_use` as scripted answers
([Several changing calls through a package](#several-changing-calls-through-a-package)).
Grants are declared as fixtures.

`jadpo test --kind contract` runs the same cases against the provider's
sandbox, in CI on a schedule
([The scheduled contract run](#the-scheduled-contract-run)). Every
written operation that isn't confirmed by a recording must have a case in
that run.

### Against the sandbox: the contract run

A contract run's case is one of the app's tests that reaches a provider
operation: through what it calls, the triggers it runs and the
subscribers its events reach. Each call its `fakes:` scripts is still
answered from the script; every other call goes through the connection
to the provider's sandbox, as `jadpo dev` lets a call through. The
connection's credential, environment and address are read as `jadpo
dev` reads them, from the environment and then `.env.local`, and every
other setting as any test reads it. A connection whose environment
chooses `live`, or whose settings nothing sets, is refused before
anything is sent
([`test.contract_refused`](../errors/test.contract_refused.md)).

An operation the app calls through its own integration, written from
the provider's documentation and confirmed by no recording, that no case
sends to the sandbox fails the run
([`test.contract_uncovered`](../errors/test.contract_uncovered.md)); a
case that scripts its answer doesn't count. The run also takes the
conformance suite of each capability one of the app's own integrations
fills, where the app's `ai:` or `email:` uses it, as `jadpo package
conform --live` runs it ([Proving a package works](#proving-a-package-works)),
held to the sandbox as the cases are.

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

An app can tell a package's publisher, through the registry, that the
provider now sends an answer the package can't decode. It opts in with
`report_decode_failures: true` in `application { }`'s `packages:`; left
out, or `false`, a contract run sends nothing at all:

```jadpo check project=contract-reports file=app.jadpo
application {
    packages: {
        report_decode_failures: true
    }
}
```

Then each answer from the sandbox that an operation of a package
installed from the registry couldn't decode is sent to
[`POST decode-failures`](#the-registry-protocol) once the cases have
run: the package's scoped name, its version, the operation, and the
answer's shape, each place in it and the kind of value there. No value
is sent: a member name that isn't a field's name, such as a customer's
id keying a map, goes as `*`, and an answer that isn't JSON has no shape
and sends nothing. The shape is taken as the case ends, so nothing else
of the answer is kept. A package from git or a folder, or the app's own
integration, has no page at the registry, and sends nothing. The same
package, operation and shape is sent once a run. The footer counts what
the registry kept:

```text
$ jadpo test --kind contract
...
✗ 1 failed  1 contract case · 1 decode failure reported
```

A registry that can't be told, or doesn't take these reports yet, is one
`alert` line, and the run's result stands. `report_decode_failures:`
holding anything but `true` or `false`, or written twice, is
[`package.decode_reports_invalid`](../errors/package.decode_reports_invalid.md),
and sends nothing.

A path, a line, `--name`, `--failed` or `--affected` runs the cases it
picks alone, judging no operation and taking no suite. A case runs once,
without the reruns with a crash at each step that `jadpo test` makes,
since each would send its calls again, and `--watch` refuses the run.

#### The scheduled contract run

`jadpo ci init github` writes `.github/workflows/jadpo-contract.yml` for
an app whose contract run sends through a connection: the run every
Monday and by hand, never on a pull request
([Generated CI](14-tooling.md#generated-ci)). Each setting the run reads
for its connections comes from the repository secret of the same name,
which you add in GitHub with the sandbox's value, so the file holds no
value:

```yaml
      - name: Run the tests against the sandboxes
        run: jadpo test --kind contract
        env:
          COURIERS_API_KEY: ${{ secrets.COURIERS_API_KEY }}
          COURIERS_ENVIRONMENT: ${{ secrets.COURIERS_ENVIRONMENT }}
```

A secret not added reaches the run empty, which counts as unset, so the
setting's default is used, or the run is refused naming the variable
([`test.contract_refused`](../errors/test.contract_refused.md)) before
anything is sent. On another CI service, run `jadpo test --kind contract`
on a schedule with the same variables set from its secrets.

> Grants as fixtures aren't built yet.

## What reviewers see
<!-- topic: what-reviewers-see -->

The approval report
([Reviewing a change](17-debugging-and-review.md#reviewing-a-change))
lists, for each change:

- operations newly called, and the domains calling them;
- data newly sent to a provider, with personal fields flagged
  ([Marking personal fields](15-personal-data.md#marking-personal-fields));
- package installs and upgrades, as the surface diff of what the app
  uses, hosts and credential schemes included
  ([Package upgrades](18-records-and-manifest.md#package-upgrades) says
  which need a person);
- services: a new or changed image, which needs an acceptance before it
  runs, and new `outbound:` grants, which need one too;
- new outside hosts, each needing an acceptance;
- third-party packages from git, marked unverified, which need an
  acceptance to install;
- connections that receive personal data but can't erase it, with their
  acceptance;
- written operations not yet confirmed.


## How the package format is read
<!-- topic: how-the-package-format-is-read -->

This is the detail behind [The package format](#the-package-format):
exactly how Jadpo reads a package's folder, its names and the lock. Read
it when you write a package by hand or a check refuses one.

- **A package's name is its folder's.** `packages/acme_couriers/v1/` is
  `AcmeCouriers.v1`: the folder's name in `UpperCamelCase` and its version
  folder, which the index has to give (`package.name_mismatch`). A version
  label is `v` and digits in groups joined by single underscores, `v2` or
  `v2024_06_20`; the lock sorts the groups as numbers.
- **What a package's code sees.** Only its own declarations, bare, and the
  built-ins: not the app's `shared/`, domains, connections or other
  packages, since an installed package is published apart from any app and
  the app's own integration is written so that it could be. Its files need
  no `use` lines. It doesn't read the app's `shared/`.
- **Bringing a package in.** `use packages/<name>` for an installed one and
  `use shared/providers/<name>` for the app's own bring the whole package
  in, as `use <domain>` does; there is no `{ ... }` form, since its names
  are always written through it. `jadpo fmt` sorts these lines after the
  domains'.
- **Names through a package.** A type (`Postcodes.UkPostcode`), a failure
  (`fails Postcodes.InvalidPostcode`), a type built from a value
  (`Postcodes.UkPostcode(text)`) and a public library's function
  (`Postcodes.uk.parse(text)`) are all written through the package's
  name.
- **Its failures.** A package's failure is known through its package in
  every `fails` list and outcome, and its code is the package's, not the
  app's: it isn't checked against the app's failure codes.
- **The index.** A `///` description is required, as are `licence:` and
  `jadpo:`; `jadpo:` is a major and minor number as text, compared with
  nothing until Jadpo has a language version to compare it with.
  `publisher:` may be left out, and is otherwise text holding a handle, `@`
  and one part of a scoped name; anything else, like any other key, is
  `package.index_invalid`. It is on the surface as `publisher @acme` and no
  part of the version: a release that only changes it needs no new major.
  `Licence.proprietary` is refused for an installed package whose lock line
  isn't a `git` source; the app's own integrations may use it.
- **`provider.jadpo`.** Its top-level keys are checked, with `hosts:`'
  (`live:`, `sandbox:`), `idempotency:`'s (with `window:` required) and
  `runs:`'s keys; the others' values are read where they are used.
  `protocol:` is required, and `hosts:` with `runs:` is
  `package.provider_invalid`. `runs:` needs `image:`, text naming the
  image with its digest, `<name>[:<tag>]@sha256:<64 hex digits>`, and
  `port:`, a whole number from 1 to 65535; `asks:` is a list of hosts'
  names, lower-case DNS labels with no scheme, port, path or wildcard.
  Anything else is `package.provider_invalid`.
- **The kind.** A package with `resources/` needs `provider.jadpo`
  (`package.provider_missing`); a provider package carrying
  `translations/` is `package.provider_translations`.
- **The digest.** `sha256:` and the SHA-256 of one line per file,
  `<the SHA-256 of its bytes>  <its path>`, paths relative to the package's
  folder in byte order, as Go's `dirhash` does; every file in the folder
  counts, hidden ones left out, so a changed, added or removed file is
  `package.digest_mismatch`.
- **A newer Jadpo's findings in a package's own code.** In an
  installed package's files, a judgement call (a declinable rule, such as
  `package.standard_candidate`) or a `publish.` rule is its publisher's to
  answer: `jadpo check`, `add` and `update` show it as an `alert` about the
  package and go on, and `--json` lists it under `package_alerts`. Any
  other error, a security rule's included, still refuses. The app's own
  integration's findings are errors.
- **What isn't compiled.** An installed package's tests (run when it is
  published, not in the app's `jadpo test`), its `recipes/` and `sample/`
  are read only for its digest. The app's own integration's tests run with
  the app's.
- **Reserved names.** `Stripe`, `Twilio` and `GitHub`, kept for official
  packages, compared by folder without underscores; only the app's own
  integration is refused one.
- **A name the app uses.** A package's folder name may not be a domain's or
  a library's, its name in code may not be a declaration's, and an
  installed package and the app's own integration never share a name
  (`package.name_taken`).
- **The lock.** `jadpo check` reads `jadpo.lock` and the committed folders
  only: each installed package needs its line (`package.not_locked`), each
  line other than a `link` its package (`package.not_installed`). A `link`
  line names a checkout, which every check compiles in the installed
  folder's place ("How packages are installed and linked").

> Capability mappings other than `receiving`'s, `email`'s, `search`'s and
> `ai`'s aren't built yet: one is `toolchain.not_built_yet` where it is
> declared.

## How the surface and the publishing bar work
<!-- topic: how-the-surface-and-the-publishing-bar-work -->

This is the detail behind [A package's surface](#a-packages-surface) and
[Developing and publishing a package](#developing-and-publishing-a-package):
what a package's surface record holds, how its version is worked out, and
what `jadpo package check` and `jadpo package show` do.

- **The surface's entries.** In the record format's order: the package;
  for a provider, `provider`; each operation of a `public resource`; each
  function of a `public library`; each `public` type (`type Name =
  Base`), then each `public` failure; each folder in `recipes/`. Each
  `public` action follows the operations ("Package actions and recipes");
  its public messages, `message translations.<message>` with their
  fields, follow the functions, and the package's entry has a `locale`
  line for each language it words
  ([Packages' text in an app](10-configuration-and-time.md#packages-text-in-an-app)).
  A library itself has no entry: its functions do. Declarations without
  `public`, and test files, are left out.
- **The package's entry.** `kind` is `provider` when the package has
  `provider.jadpo`; `licence` is the `Licence` variant's name (`mit`), as
  `protocol json_http` and `credential bearer` are written; `jadpo` is the
  index's text; `guide GUIDE.md` when the package carries one; `version`
  when it is known (below), and left out of an own integration's surface.
- **The provider's entry** holds `protocol`, `host live` and `host
  sandbox`, `runs image`, `port` and each `asks` host, `credential`, and
  `idempotency header` and `window`.
- **Facts written as Jadpo writes them.** A type's own rules are fields
  sorted by name (`max_length: 8`); an object's fields are `name: Type`
  sorted by name, a field's own rules in braces after its type (`Text {
  max_length: 4 }`) and `default` after it; an enum's variants are
  `variant` facts sorted, a variant's fields indented under it; a
  function's `signature` is its parameters and result without its
  failures, each failure a `fails` line; an operation's `request` is its
  method and path, then `input`, `output`, `output_at`, `changes`,
  `idempotent`, `fails`, `source` (`written` or `imported`, with its
  documentation page) and `confirmed` when `recordings/<resource>.<operation>.json`
  exists; a failure's are `kind`, `code` and `message`, then
  `wire_status` and `wire_name` (quoted) where it gives them. Names are
  written as the package writes them, bare.
- **Where surfaces live.** `jadpo package check` writes an installed
  package's, in its own repository, beside `package.jadpo`; in an app it
  is held by the package's digest, so `jadpo check` doesn't regenerate it
  and `jadpo records` doesn't list it (a newer Jadpo writing surfaces
  differently would otherwise fail every app on code it can't change). `jadpo
  check` writes each own integration's to
  `build/providers/<name>/<version>/surface.jadpo_record`.
- **`jadpo package check`** takes the package's folder, by default the one
  it runs in, which must hold `package.jadpo`. It copies the package into a
  scratch app as its own integration (the golden rule), so a package may take
  a reserved name there, and shows every path
  relative to the package's folder. Its bar is a row per item, each passed,
  failed or not checked yet; the surface is written when the package
  compiles and its version is allowed, even while another item fails, so
  the surface diff is there to read.
- **The version.** A release is a git tag `v<version>` whose committed
  `surface.jadpo_record` names the package. With none, the first release
  is the major version the label names (`v2` is 2.0.0, `v0` is 0.1.0, a
  dated label such as `v2024_06_20` 1.0.0). Only the releases the checkout
  grew from count, so a tag made later, on its branch or another, is never
  what it is compared with. When nothing in the package's folder changed
  since the newest of them, its version is that release's, and it is
  checked against the release before it, as publishing checks it.
  Otherwise the surface is compared with that release's, entry by entry:
  a removed entry, or an entry whose facts changed (a new `fails`, a
  field retyped or added, a variant added, a licence changed, a host moved
  or dropped), breaks an app and is refused; only new entries, a new host
  in the provider's entry, or a new `jadpo` or locale in the package's
  entry, is the next minor version; nothing but descriptions, files,
  sources and recordings is the next patch. A breaking change is a
  new package (`Postcodes.v3`), not a new number. Outside git, every
  check is a first release.
- **The bar's tests** are the package's own `.test.jadpo` files, run in
  the interpreter in the scratch app.
- **`type.standard_exists` in a package** is held to its public types
  only: a type the package keeps to itself is what it decodes the
  provider's shape into before a value leaves. The words are a package's:
  convert at the edge, in the package.
- **`jadpo package show`** finds a package by its folder's name
  (`postcodes`), its name in code (`Postcodes`) or with its version
  (`Postcodes.v2`), and one installed from the registry by its registry
  name too (`@acme/postcodes`, or `postcodes` for Jadpo's own
  `@jadpo/postcodes`), as `update` and `remove` do. `add` from the
  registry ends with that name in its hint, so the hint and the command
  agree. It finds a declaration by the name the app writes after
  the package's (`uk.parse`, `UkPostcode`, `bookings.create`). An
  installed package's version and source come from its lock line; the
  app's own integration's source is "the app's own". Lists cut a long
  line with `…`; the declaration's own screen and `--json` hold it whole.

> Polls and capability mappings aren't in the surface yet, and settings,
> webhooks, polls and erasure aren't in the provider's entry yet.

## How a release's facts, change record and fingerprints are worked out
<!-- topic: how-a-releases-facts-change-record-and-fingerprints-are-worked-out -->

This is the detail behind [What a release shows](#what-a-release-shows),
[The changelog](#the-changelog), [Search](#search) and
[The verifier](#the-verifier): what `jadpo package check` prints above its
bar, and what `jadpo package verify --json` writes.

> **The facts cover what the code can do.** An operation of a resource the
> package keeps to itself reaches the host and can change something there
> as much as a public one does, so `hosts` and `changing_calls` list every
> operation, and a hostile release can't hide a call behind a public
> action. `hosts` are the provider's `hosts:` and each `asks` host, or "the
> service Jadpo runs" and "the address its connection gives" where it names
> none. Each marked field is listed for each host it reaches, with its
> operation and categories, and `decided_only` when the value only decides
> what is sent; `not_personal` lists each field labelled `personal: none`
> the same way, with its operation. `storable_types` are every public type of a library
> package, and of a provider's only the plain values, never an object or
> an enum. `standard_candidates` are `package.standard_candidate`'s
> findings on the package's types, which a package that compiles has
> declined, each with the standard type it may be, or `personal:` for free
> text left unmarked. `last_contract_run` is when the newest recording was
> made, from the `recorded` lines `jadpo package record` keeps in
> `recordings/recorded.jadpo_record`, and `null` with none. The Jadpo
> releases it works with are the registry's to add, so `verify` leaves
> them out.
>
> **The change record.** It compares the surface with the last release's:
> a new entry is `added`, one gone `removed`, a new `fails` line
> `new_failure`, a new host `new_host` on `provider`, and any other change
> to an entry's facts one `retyped`, whose `detail` says what it says now
> and what it said (`max_length: 30, was max_length: 20`). Descriptions,
> files, sources and recordings alone aren't changes. Comparing the two
> releases' facts gives `personal_data_sent`, once per field and host, and
> `marked_not_personal`, once per field, where a field the last release
> sent with a category is now labelled `none` (`Customer.notes, was
> health`). A
> last release this Jadpo can't compile has no facts, so everything now
> sent counts as new. `jadpo package check` writes `CHANGELOG.md`'s list
> from these entries, a line each, and a first release's list is "first
> release".
>
> **The previous release's examples and tests** run in a scratch app of
> their own: the new package's files without its own tests, and the last
> release's `.test.jadpo` files and description examples placed beside
> them. A release at a tag is read from git; `verify` is given its folder.
> Each one that fails is a `behaviour_changed` entry, whose `detail` is its
> name and whose declaration is the public call it makes, on the line that
> failed if it can tell. One that no longer compiles has failed too, so a
> release can't hide a change by removing a helper an old test leans on.
> Recordings aren't run again: the new package's own are, by the bar.
>
> **A fix** is a line beneath the new version's list in `CHANGELOG.md`,
> ``Fix `uk.parse`: why it had to change``, naming the entry's declaration.
> It says why as well, so it needs no other text, and its reason is the
> entry's `why`. A mark with no reason is no mark. Without one, the bar's
> `behaviour` row fails with `publish.behaviour_changed`. While the version
> row itself is refused the behaviour row waits, since a breaking change
> usually fails those examples too.
>
> **A new major version** is compared with the newest release of any label
> of the package's name in code, so `Postcodes.v3`'s first release shows
> what changed since `Postcodes.v2`'s last. Its version is still the one its
> label names, nothing in the change record refuses it, and its behaviour
> row says "a new major".
>
> **`jadpo package verify <folder> [--previous <folder>]`** is this bar on a
> commit as it stands: it writes nothing, and reads no git tags. A
> `surface` row checks the committed `surface.jadpo_record` against the
> code, and the `changelog` row checks the list under the version's heading
> against the change record, each `publish.stale_files` when it differs.
> The previous folder's version is the one its committed surface says, and
> it has to be a release of the same name in code. With no `--previous` it
> is a first release. Its JSON holds `package`,
> `version`, `passed`, `bar`, `surface` (the record's text), `facts`,
> `change_record`, `fingerprints`, `previous` (`since`, `ran`, each `failed`)
> and `jadpo`, the release it was checked with. Its screen is `check`'s,
> without the `Wrote` line or the hint, and its footer counts the
> fingerprints.
>
> **Fingerprints.** Each public declaration has `source`, the SHA-256 of its
> tokens as the formatter writes them, leaving out its description,
> comments, visibility, `decline` lines and its own name. A function's or
> action's parameters and variables are named by their position, as the
> similar-helper check names them, so a renamed and reformatted copy has the
> same `source`. A type's fields keep their names, since they are what it
> is. Each operation, action and function also has `shape`: `inputs` and
> `output` reduced to standard types and their constraints (`Text {
> max_length: 20, min_length: 5 }`, `{ note: Text?, outward: Text }`,
> `Enum { england, wales }`, with `…` where a type comes round to itself),
> `failures` reduced to their kinds, `effects` (`calls`, `changes`), and a
> `digest` of those for an exact match. A recipe has none: it isn't part of
> the compiled package.
>
> What `check` prints, for a provider package with a release behind it:
>
> ```text
> $ jadpo package check
> Facts
>   kind      provider
>   hosts     https://api.acme-pay.example
>             https://sandbox.acme-pay.example
>   changes   customers.create
>   erasure   not declared
>   storable  CustomerId
>   failures  none
>   contract  1 of 2 operations confirmed
>
> Personal data sent
>   to https://api.acme-pay.example
>   to https://sandbox.acme-pay.example
>   customers.create  CustomerRequest.notes  health, sensitive
>
> Changes since 1.0.0
>   + new host       provider          https://sandbox.acme-pay.example
>   + personal data  customers.create
>     CustomerRequest.notes to https://sandbox.acme-pay.example
>
> Publishing bar
> ...
> ```
>
> A row is left out only where the package's kind can't have it, so a
> library's block is its kind, what an app may store and what can fail, and
> `standard` shows only when there is one. `jadpo package show` prints the
> same block, and `--json` holds every fact whole, with each host's
> operations.

## How the registry commands work
<!-- topic: how-the-registry-commands-work -->

This is the detail behind [Installing and updating from the
registry](#installing-and-updating-from-the-registry), [Yanks, takedowns and
advisories](#yanks-takedowns-and-advisories), [Search](#search) and
[Developing for the registry](#developing-for-the-registry): what each
command does and shows. The registry is `https://jadpo.dev/registry/v1/`;
`JADPO_REGISTRY` names a stand-in, over HTTPS or on this machine, such as
`https://staging.jadpo.dev/registry/v1/` or a local registry, and
`JADPO_REGISTRY_KEY` the keys it signs its head with. A registry that
can't be reached, or whose answer doesn't fit the protocol, is
[`registry.unreachable`](../errors/registry.unreachable.md).

> **`add` and `update` take a release in this order**, and stop at the first
> that fails (`install.not_proved`), leaving the lock and `packages/` as they
> were: the release's details; the log's head, signed by a key it holds when
> it holds any for this registry, which has to extend the last
> one kept in `.jadpo/registry_head`, by `log/consistency`; `log/proof` at
> that head; the head kept; the archive, whose files have to have the digest
> the log holds; then the checks for a package from anywhere, compiling it
> and comparing its surface with its code; and lastly that the files are what
> the registry said: its name in code, its publisher (the scope of the name
> asked for), its version, its digest and the surface it shows. The facts on the screen are worked out from those files,
> not taken from the registry.
>
> ```text
> $ jadpo package add @acme/postcodes
> ✓ Added Postcodes.v2 2.1.0
>     folder     packages/postcodes/v2
>     source     registry @acme/postcodes
>     publisher  @acme, verified
>     age        first released 2026-08-14, 81 days ago
>     log        entry 412 of 1024
>     surface    matches its code
>
> Facts
>   kind      library, pure
>   storable  OutwardCode, UkPostcode, WrittenPostcode
>   failures  uk.tidy: InvalidPostcode
>
> ✓ package added  Postcodes.v2 2.1.0 · 1 function · 3 types · 1 failure
>
> → jadpo package show @acme/postcodes  shows what it offers
> ```
>
> The lock's line is `package Postcodes.v2 version 2.1.0 registry
> @acme/postcodes digest sha256:…`. A yanked release is `install.yanked`, even
> named with `--to`; a pre-release is taken only when named.
>
> **`update`** chooses among the installed major version's releases that
> aren't yanked or pre-releases: the newest at least three days old or marked
> urgent. A time that can't be read, or one still to come, is never old enough.
> It never goes down, and a new major is named and left, since it is a new
> package beside the old (`jadpo package add`). What it leaves is listed:
>
> ```text
> $ jadpo package update postcodes
> Newer, not taken
>   2.2.0  1 day old, taken from 2026-11-05
>   3.0.0  a new major, added beside this one with `jadpo package add`
>
> ✓ Postcodes.v2 is up to date  2.1.0 · registry @acme/postcodes · 2 newer
>
> → jadpo package update postcodes --to 2.2.0  takes it now, after showing its facts
> ```
>
> When it takes one, it shows when that was released, the facts, a new
> publisher, the surface's changes and every change record entry since the
> installed version. An urgent release says why, from the advisory against
> what is installed:
>
> ```text
> $ jadpo package update postcodes
> ✓ Updated Postcodes.v2 from 2.0.0 to 2.0.1
>     folder    packages/postcodes/v2
>     source    registry @acme/postcodes
>     released  2026-11-03, today
>     urgent    ADV-7: Reads the wrong outward code.
>     surface   matches its code
>
> Facts
>   kind      library, pure
>   storable  UkPostcode, WrittenPostcode
>   failures  uk.tidy: InvalidPostcode
>
> Change record, 2.0.0 to 2.0.1
>   ~ behaviour changed  uk.parse  a fix: it read the wrong outward code
>
> ✓ package updated  Postcodes.v2 2.0.1
>
> → jadpo check  checks the app against 2.0.1
> ```
>
> **`search <words>`** sends the words, and `--kind`. `--from` and `--to` read
> a standard type as it is, or a type of the app in this folder, whose shape is
> what goes: `Text { max_length: 12 }`, never a name or source of the app's.
> Results keep the registry's order, the standard library's first:
>
> ```text
> $ jadpo package search uk postcode
> Standard library
>   text.upper                Its account mentions postcode.
>
> Packages
>   @acme/postcodes uk.parse  Its account mentions uk, postcode.
>
> ✓ 2 found  1 in the standard library · 1 in a package
>
> → jadpo package add @acme/postcodes  installs the first package found
> ```
>
> **`audit`** asks about the lock's `registry` lines and sends nothing when
> there are none, and the others are counted as not checked. A declaration is
> reached when the graph's calls, uses and raises lead to it from anything of
> the app's own, tests left out. An app with errors has holes in its graph, so
> every advisory against it counts as reached.
>
> ```text
> $ jadpo package audit
> error: `Postcodes.uk.parse` has an advisory: ADV-7
>   reason: Reads the wrong outward code. It is against 2.0.0 to 2.1.2, and the app has 2.0.0 and reaches it.
>   next: Run `jadpo package update postcodes`, or give `--to` a release that fixes it (human)
>   rule: package.advisory
>
> Not reached
>   ADV-9  Postcodes.OutwardCode, 2.0.0 to 2.1.2: Too short for some codes.
>
> ✗ advisories the app reaches  1 reached · 1 not reached · 1 package
>
> → jadpo package update postcodes  takes a release that fixes it
> ```
>
> **`publish [--dry-run]`** runs in the package's own repository, with the
> package at its root. The tag is `v` and the version its committed surface
> says, and the repository is `origin`'s address, an ssh one as the same
> repository's `https://` address. It stops with `publish.not_at_tag` unless
> the checkout is that tag's commit, unchanged, and `origin` has the tag at the
> same commit, then runs the bar as `verify` does against the tag before, then
> asks the registry and waits up to 20 minutes for its verifier. A dry run
> passes in any state but `failed` or `cancelled`, and nothing it does is
> published. A package with no publisher stops at the bar, having asked
> nothing (`publish.publisher_missing`). A failed `publisher` row, or facts
> naming another publisher than the checkout does, is
> `publish.publisher_mismatch` rather than `publish.failed`.
>
> ```text
> $ jadpo package publish
> ✓ Asked the registry to release Postcodes.v2 2.1.0
>     publisher   @acme
>     repository  https://github.com/acme/postcodes
>     tag         v2.1.0
>     state       pending
>
> Registry's bar
> ✓ compiles  no errors
> ✓ tests     3 tests
>
> ✓ checked  Postcodes.v2 2.1.0 · not published yet
> → https://jadpo.dev/account/release?id=rel_7d2a  publish it there with your passkey
> ```
>
> The page is on the site the registry is served from: the registry's
> address without `/registry/v1/`, so a stand-in named by `JADPO_REGISTRY`
> gives its own site's page. `--json` gives it as `page`.
>
> **`preview [<folder>]`** serves one read-only page on this machine, on a port
> the system picks, until it is stopped: the verdict, its facts, its changes
> since the last tag, the publishing bar, its surface, changelog and guide, by
> the same run of the bar as `verify`, which writes nothing. It runs the bar
> again only when the package's files have changed. What only the registry can
> add, the written account, whether its publisher is verified, the Jadpo releases it works with and
> the last contract run, is named and not imitated.
>
> ```text
> $ jadpo package preview
> jadpo package preview  Postcodes.v2 · nothing is published · ctrl-c stops it
>
>   page  http://127.0.0.1:50321/
> ```

## How packages are installed and linked
<!-- topic: how-packages-are-installed-and-linked -->

This is the detail behind [Installing safely](#installing-safely): what
`jadpo package add`, `update`, `remove`, `link` and `unlink` do, and what
each refuses.

- **Where `add` installs from.** A folder holding `package.jadpo` is a
  `path` source, locked relative to the app's root (`../postcodes`);
  `<repository>@v<version>` is a `git` source. A repository written
  `host/owner/name` is fetched over HTTPS, a URL (`https://`, `ssh://`,
  `file://`, `git@host:`) as written, and a folder on this machine
  (starting `.` or `/`) from its path, locked relative to the root. Git
  runs with the developer's or CI's own access and never prompts. A Jadpo
  app's folder (another app's OpenAPI) and a bare name (the registry)
  are in the note at the end. A source whose path has a space is
  refused, since the lock writes each as one word.
- **A git release.** The repository is cloned with nothing checked out,
  the tag's commit is checked out, and the package is at the repository's
  root. The lock records the repository as written, the tag and its
  commit. A tag the repository lacks names the tags it has
  (`install.fetch_failed`).
- **Verification at install.** The package is compiled as the app's own
  integration in a scratch app (the golden rule), and must have no errors;
  the surface its code gives at the version its committed
  `surface.jadpo_record` names has to be that file byte for byte, and for
  git that version has to be the tag's (`install.surface_mismatch`). Only
  then are its files copied, leaving out hidden ones (`.git`) and a
  `build/` at its root, through a hidden folder beside the target so a
  failed copy leaves the old one, and its digest is worked out as "How the
  package format is read" says.
- **What `add` refuses.** A package already in the lock (`update` moves
  it); a package whose name the app's own code uses, which is installed,
  checked and undone, showing `package.name_taken`. A package from git
  installs, and `jadpo check` then needs a person's acceptance of it
  (`PackageChange.git_source`).
- **`update <name>`.** A `path` package is verified again from its folder;
  a `git` one moves to the newest `v<version>` tag whose committed surface
  names the same package, never to an older one, and a folder or tag now
  holding another major version is refused, since that is a new package.
  It prints the review
  [Package upgrades](18-records-and-manifest.md#package-upgrades)
  describes: each surface entry added, changed or removed, `used by the
  app` when the app's code writes it or reaches it, through the package
  (`Postcodes.uk.tidy`) or a connection to it, and under `Needs a person`
  each change an acceptance must list. A linked package is unlinked first. An installed
  folder changed by hand (`package.digest_mismatch`) is installed again
  from its source, at the release the lock names when there is none
  newer, so `update` is also how a changed package is put back.
- **`update <name> --plan`.** It fetches and verifies the release
  `update` would take and writes nothing. The app is compiled against it in
  a scratch copy of the project, held in memory, the package's folder and
  lock line replaced there and nowhere else. Each entry of the release's
  change record is followed through the app's graph as it stands, along the
  walk [`jadpo impact`](14-tooling.md#jadpo-impact) takes, to the actions,
  routes, jobs (schedules and subscribers) and entities' stored fields it
  reaches; an entry that reaches nothing says so, and an added one never
  reaches anything. A package's or provider's own entry, such as a changed
  host, reaches every call into the package. Then come the errors `jadpo
  check` would show against the release that it doesn't show now, with
  where each is; the records that would be out of date; the changes to the
  schema the next migration would hold, each with the decision it needs;
  and the review under `Needs a person`, as `update` prints it:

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

  The change record is the registry's for a package from there, every
  entry since the installed release. For a folder or a git package it is
  worked out as the verifier works one out, from the two surfaces and the
  two releases' facts, without running the installed release's tests, so
  it has no `behaviour changed` entry. The plan exits 0 whatever it finds.
  With `--json`, `data` holds the `package`, `from`, `version` and
  `source`, `updated: false`, the `change_record`, each entry with what it
  `reaches` (`actions`, `routes`, `jobs`, `stored`), the `errors` (`rule`,
  `message`, `path`, `line`), the `records`, the `migration` (each `change`
  and its `decision`) and the `review`. `--plan` with any other action is
  `cli.package_arguments`.
- **`remove <name>`.** Refused while a file of the app's has `use
  packages/<name>` (`install.in_use`), naming each; otherwise the folder
  and its lock line go, and the lock stays, possibly empty. A linked
  package is unlinked first.
- **`link <folder>`.** The lock's line becomes `link <path>`, the path
  relative to the root, and the line it replaced is kept in
  `.jadpo/links` (in the lock's format, `.jadpo/` git-ignored) for
  `unlink`. The installed folder stays. Every load reads the checkout's
  files, without hidden ones or its `build/`, in the installed folder's
  place, so `jadpo check`, `test` and `dev` compile the app against it;
  `jadpo check`, `link`, `test` and `dev` show its problems at the
  checkout's paths. A checkout with no
  `package.jadpo` can't be read. `link` itself shows the app's check
  against it. `jadpo dev` and `jadpo test --watch` watch the checkout as
  they run ("A package's names, and watching a linked checkout", below).
- **Where a link is refused.** CI is the `CI` variable set to anything but
  empty, as CI services set it and as `jadpo suggest share` and the
  terminal's animation already read it; there `jadpo check` and `jadpo
  test` refuse each link (`install.link_refused`).
  [Tools](14-tooling.md) names no release or production profile, and
  every production build goes through `jadpo build`, which refuses a link
  whatever the environment.
- **`unlink <name>`.** Puts back the line `link` kept; with none (a
  package linked before it was installed), the lock no longer names it and
  the hint says to add it.
- **Examples.** A ```` ```jadpo ```` block in the `///`
  description of any public declaration; other fences are prose. Each runs
  as a test named `example of <name>` (then `example 2 of <name>`), placed
  after the package's own tests in the test file beside the declaration's
  file, in the scratch app. One that doesn't compile is shown at its line
  and left out so the rest run. A failure counts as shown when an example
  or one of the package's tests has a line calling the function with
  `fails <Failure>`. The bar's row counts examples; the package's own
  tests stay the `tests` row.
- **The changelog.** `CHANGELOG.md` beside `package.jadpo`,
  part of the package and its digest: `# Changelog`, then a `## <version>`
  section per version, newest first. For a new version `jadpo package
  check` writes the list as the first list under its heading (`- first
  release`, ``- added type `OutwardCode` ``, or `- no change to what it
  offers` for a patch), and everything beneath it is the author's. While
  the top section's version isn't a released tag, its heading and list
  are rewritten and the author's text kept, so a change before the tag
  updates it; a released section is never rewritten. A new version whose
  section has no text of the author's fails the bar
  (`publish.changelog_missing`); an already released one passes.

> A registry name or a bare one goes to the registry ([How the registry
> commands work](#how-the-registry-commands-work)). Not built yet: adding
> another Jadpo app's folder says `toolchain.not_built_yet`. Outside CI,
> `jadpo build` still builds against a link.

## How connections to packages are read
<!-- topic: how-connections-to-packages-are-read -->

This is the detail behind [Connecting in `app.jadpo`](#connecting-in-appjadpo):
which keys a connection to a package takes and needs, and what
`jadpo check` writes about the hosts it reaches.

- **Naming the package.** `package:` names a provider package the app
  holds, installed or its own, by its name and version
  (`AcmeCouriers.v1`), as the lock does; `app.jadpo` needs no `use` line
  for it. A version the app doesn't hold names the ones it does; a library
  package is refused, since it needs no connection
  (`connection.package_unknown`).
- **The keys.** A connection to a package takes `package:`, `domains:`,
  `credential:`, `environment:`, `host:`, `timeout:`, `retry:`,
  `max_concurrent:`, `webhooks:`, `erasure:`, `development:`, `polls:`
  and `outbound:`, and each setting its package declares; anything else is
  `connection.key_invalid`, with the nearest key. Each is read where it
  `connection.key_invalid`, with the nearest key. Each is read where it
  is used. Driver connections keep their own keys.
- **What a package needs.** `domains:` always, a list of the app's
  domains by name, each once and at least one.
  `credential:` exactly when `provider.jadpo` names a `credential:`
  scheme, read from a `secret: true` setting. `environment:` exactly when
  the package has `hosts:`, read from a `ProviderEnvironment` setting, the
  new built-in enum (`.sandbox`, `.live`); a value written in source is
  refused, so each deployment says which it calls. `host:` exactly when
  the package has neither `hosts:` nor `runs:`, read from a `Url` setting
  (or a type built on it); beside `runs:` it may be given, and beside
  `hosts:` it is refused. A missing one is `connection.key_missing`, a
  value of the wrong kind `connection.value_invalid`, a key the package
  doesn't take `connection.key_invalid`. That a host is HTTPS is checked
  when calls go out, since a `Url` setting may hold
  `http://`.
- **A package's settings.** `provider.jadpo`'s `settings:` names each
  setting and its type, one of `Text`, `Int`, `Decimal`, `Bool` and
  `Duration` (`package.provider_invalid` otherwise), and every connection
  gives each, written out or read from a setting whose type is built on
  it, unless the setting has a `default:`: `message_stream: Text {
  default: "outbound" }`, a literal of its type and the block's only key
  (`package.provider_invalid` otherwise), given to a connection that
  leaves the setting out.
- **The network report.** `build/report/network.md` and `.json`, written
  by `jadpo check` once the connections and their addresses read cleanly,
  designed with the CLI design language's calm, plain rules: a title, one
  sentence, and one table row per host in order of connection and host,
  with no times or totals, so a change is a one-line diff. A package's
  live and sandbox hosts each get a row, `when` its environment setting
  says so; a package with no fixed host is listed at the address in its
  `host:` setting; a package Jadpo runs, as the service it runs from its
  image. Database and cache connections are listed at their `url:`
  setting, for the domains whose entities they store; the disk driver
  reaches no host and isn't listed. The JSON gives each host's
  `connection`, `address`, `setting` or `service`, `when`, `for` and
  `domains`. The manifest has a `host` node for each row, under its
  connection, and the graph's diff says which changes to them need a
  person ([Package upgrades](18-records-and-manifest.md#package-upgrades)).
- **How the seam finds a connection's driver.** The capability seam
  asks the host for `capability(connection)`; a host gives a driver only
  for a connection whose declared driver it carries. Natively and in
  `jadpo dev` that is the disk driver for the stores of files the running
  program's plan lists (re-read after every reload); in `jadpo test` the
  in-memory store for the same list, which the executor gives the test's
  host. A package's connection is given the package driver ("How provider
  calls are made"), or in `jadpo dev` and `jadpo test` the package's fake
  ("Fakes and the development call log").

- **`outbound:`.** Taken only by a connection to a package with `runs:`
  (`connection.key_invalid` otherwise), it is a list of hosts its
  package's `asks:` lists, each once; another is `connection.value_invalid`.
  A host the package asks for that the connection doesn't grant is
  `connection.asks_not_granted`, at the connection's name, naming the
  `outbound:` line that grants it; it is a judgement call, declined with
  a reason above the connection, since a service may work without a host
  it asks for. A connection that gives `host:` runs its service elsewhere,
  so Jadpo grants it nothing and asks nothing.
- **The network record.** A connection to a package Jadpo runs has a
  `service <image>` line, and a `host <name>` line for each host granted
  to it. A `service` line new on the connection, or naming another image,
  is `PackageChange.service_image`, the connection its subject; a new
  `host` line is `NetworkChange.host_added`, as for any connection.

## A package's names, and watching a linked checkout
<!-- topic: package-names-and-linked-checkouts (was a-package-s-names-and-watching-a-linked-checkout) -->

How a name written through a package is told apart from the app's own,
and how `jadpo dev` and `jadpo test --watch` follow a package you have
linked to a checkout you are working on.

- **Where a package's name must be unique.** In its package only. Two
  declarations of one package can't share a name
  (`semantic.duplicate_declaration`), but none clashes with the app's,
  of any kind and wherever it is declared (a domain, `shared/`, public or
  not), nor with another package's: `Postcodes.uk.tidy` beside the app's
  action `tidy`, or `Postcodes.UkPostcode` beside the app's
  `UkPostcode` and `ZipCodes.UkPostcode`, are three things. Their file
  names never fold together either, since each package is its own
  folder. A package's library may be named as an app's library or
  domain is, since it is always written through its package.
- **Which one a name means.** In the app, a bare name is always the
  app's and `Postcodes.<name>` always the package's, so returning
  `Postcodes.UkPostcode` where the app's `UkPostcode` is declared is
  `type.mismatch`. Inside a package, a bare name is the package's own. Failures keep their package too: `fails
  Postcodes.InvalidPostcode` and the app's `fails InvalidPostcode` are
  told apart in tests and at runtime.
- **What a watch watches.** The files every load reads: for a linked
  package, its checkout's sources and data, each at its path in the
  package's folder (`packages/postcodes/v2/libraries/uk.jadpo`), and not
  the installed copy, which stays as it was. The watcher reads the lock at
  every look, so `jadpo package link` or `unlink` while `jadpo dev` or
  `jadpo test --watch` runs moves the watch, and `test --watch` reads the
  whole folder again from where it now lives. A save in the checkout gets
  the watcher's guard for a file emptied mid-save. `jadpo dev` loads the
  project afresh on each save, so it needs nothing more.
- **Where its problems show.** At the checkout's paths in `jadpo test`,
  `test --watch` and `jadpo dev`, as `jadpo check` shows them, since
  that is where they are fixed; the rule line still names the save at
  the package's path, as the project reads it.

## Two versions side by side, lazy loading and the package cache
<!-- topic: two-versions-side-by-side-lazy-loading-and-the-package-cache -->

How an app holds two major versions of one package while it moves
between them, and how Jadpo avoids compiling and checking package code
the app doesn't use.

- **When names carry the version.** Exactly while the project holds two
  versions of one package of the same kind, both installed in
  `packages/<name>/` or both the app's own in `shared/providers/<name>/`:
  then every name written through either carries its version
  (`Postcodes.v3.UkPostcode`, `Postcodes.v3.uk.parse(...)`), and one
  without it is `package.version_needed`, naming both. With one version
  held, a name never carries it, so there is one way to write each name;
  one that does is `package.version_unneeded`, with the edit that drops
  it. An installed package and the app's own of one name stay a clash
  (`package.name_taken`), never two versions. Two versions are two
  packages throughout: their declarations never clash, their failures are
  told apart, and the graph and the interpreter know each version's
  declarations by its own name (`Postcodes.v2.uk.parse` beside
  `Postcodes.v3.uk.parse`). A package's own code still writes its names
  bare. A name the package declares that looks like a version (a library
  called `v2`) is the declaration, not a version.
- **The `use` line.** `use packages/postcodes` names the folder, so it
  brings in every version held there; there is no `use` line per version.
- **The lock and connections.** Each version has its own line, as
  `Postcodes.v2` and `Postcodes.v3`, sorted by name, then major version
  ([Review and records](18-records-and-manifest.md)). A connection names
  one version in `package:`, so two versions of a provider are two
  connections.
- **The commands.** A package's folder or code name (`postcodes`,
  `Postcodes`) names both versions, so `jadpo package show`, `update`,
  `remove` and `unlink` refuse it and ask for the version
  (`cli.package_arguments`). `add` installs a second major version beside
  the first. `remove` refuses a version while the app's code writes a
  name through it (`install.in_use`), not while the `use` line stays for
  the other version. `update`'s review marks an entry `used by the app`
  when the code writes it through that version.
- **Translations side by side.** The app words a library package's
  messages under its folder's name (`postcodes: { }`,
  [Packages' text in an app](10-configuration-and-time.md#packages-text-in-an-app)),
  which two versions would share, so while two are held the version
  joins the key (`postcodes_v3: { }`), as it joins the names; with one
  held, the key stays the folder's name.
- **Lazy loading.** A package's index and `provider.jadpo` are always
  read; an installed package's `resources/<resource>.jadpo` is compiled
  only once code outside every package writes `<connection>.<resource>`
  for a connection to it. Its bytes still
  count towards the digest, so a changed resource the app doesn't call is
  still `package.digest_mismatch`. The app's own integrations are its
  code, compiled whole, and so are an installed package's types,
  failures and libraries, which the app's names reach directly. Once
  reached, a resource stays compiled for the life of `jadpo dev`, `test
  --watch` or the language server. `jadpo package show` reads a package
  whole.
- **The package cache.** `jadpo check` keeps an installed package's check
  in `~/.cache/jadpo/packages/<digest>/<compiler>` (under
  `$XDG_CACHE_HOME` when it is set): the paths of the package's source
  files it checked with no problem. A later check skips those files' own
  checks; their declarations are still read for the app's. The compiler
  is its version and the size and modification time of the running
  `jadpo`, so a rebuilt compiler never trusts an older one's check. Only a
  package whose files match its lock line's digest is cached, never a
  link; with no home folder, or a cache that can't be read or written,
  every file is checked. The other commands check every file.
- **Connection names.** A connection, to a package or a
  driver, named like one of the app's domains or libraries is
  `semantic.duplicate_declaration` at the connection in `app.jadpo`,
  under "Connecting in `app.jadpo`". A package's library isn't one of the
  app's, so it never clashes.


## How the OpenAPI importer reads a document
<!-- topic: how-the-openapi-importer-reads-a-document -->

This is the detail behind [Where packages come from](#where-packages-come-from):
what `jadpo package import openapi <file>` reads from a provider's OpenAPI
document, what it writes, and what it leaves for you or your agent to
check.

- **Where it writes.** Always the app's own integration,
  `shared/providers/<name>/<version>/`; installing another Jadpo app's
  package into `packages/` is `jadpo package add`. The name
  and version are `--as AcmeCouriers.v1`, or the document's title in
  `UpperCamelCase` and its version's major number (`1.4.0` is `v1`), or
  its date (`2024-06-20` is `v2024_06_20`), else `v1`, as for a Jadpo
  application, whose document's version is a hash of its record.
- **What it reads.** OpenAPI 3.0 and 3.1 as JSON, from a local file. YAML
  and Swagger 2.0 are refused with what to do (`cli.package_unreadable`
  and `cli.package_not_openapi`, listed under
  [Command-line errors](14-tooling.md#command-line-errors)). Nothing is fetched.
- **The files.** `package.jadpo` with `Licence.proprietary` (an own
  integration may use it) and `jadpo: "1.0"`; `provider.jadpo` with
  `protocol: Protocol.json_http`, `imported: { file: digest: }` (the path
  from the project's root and `sha256:` of the file's bytes), `hosts: {
  live: }` from the first absolute server, and `credential:
  CredentialScheme.bearer` or `.basic` from the security schemes; a
  resource per tag, in `resources/`, every resource `public`; the types
  and failures the operations reach, each `public` in its own file, and
  nothing else of the description. Every operation is `source:
  PackageSource.imported`.
- **Operations.** By path, then `get`, `put`, `post`, `delete` and
  `patch`. A resource is the operation's first tag in `lower_snake_case`,
  else its path's first fixed segment that isn't a version. On the
  resource's shortest fixed path an operation is `list` or `create`; with
  one placeholder after it `get`, `update` (`replace` for a `PUT` beside a
  `PATCH`) or `delete`; any other is its `operationId` in
  `lower_snake_case`, or a Jadpo application's method and fixed segments
  (`post_archive`). Its input is its body's type when it has no
  placeholders or query parameters, else `<Resource><Operation>Input`
  holding them and the body's fields; header and cookie parameters and a
  body that isn't JSON are left out and listed. Its output is its lowest
  `2xx` answer's JSON body.
- **What it can't know from another provider** is written the safe way
  and listed: `changes: true` for every method but `GET`, no
  `idempotent:`, no `idempotency:` or `error_code:`, and no sandbox host.
  Each documented refusal the driver reads as a failure, a `4xx` but
  `401`, `403`, `408` and `429`, is one failure per status, named by its
  reason phrase (`NotFound`, `Refused418` for one with none), of the kind
  its status says (`400`, `413`, `415` and `422` `invalid_value`; `404`
  and `410` `not_found`; `409`, `412` and `423` `conflict`; any other
  `rejected`) and read by `wire_status:` alone, listed on each operation
  that documents it. The provider's text for each refusal is left to
  check, with the answer's description, since only its answers say what
  it sends ([A provider's failures](#a-providers-failures)).
- **Types.** The exact mappings of
  [Mapping imported types to standard types](#mapping-imported-types-to-standard-types)
  (`date-time` `Instant`, `date`
  `CalendarDate`, `email` `Email`, `uri` `Url`, `uuid` `Uuid`, `ipv4` and
  `ipv6` `IpAddress`, `byte` `Bytes`, `duration` `Duration`, and an
  enumeration of ISO 4217 codes `Currency` or of ISO 3166-1 codes
  `Country`), `integer` `Int`, `number`
  `Decimal`, `boolean` `Bool`, an array `List` (`Set` with
  `uniqueItems`), an object of one kind of value `Map<Text, V>`, and their
  rules (`minLength`, `maxLength`, `pattern`, `minimum`, `maximum`,
  `minItems`, `maxItems`). A field not `required`, or `nullable`, is `?`.
  An object or enumeration inside another is a type of its own,
  `<Parent><Field>`; a constrained item of a list is a refined type,
  `<Parent><Field>Element`. A schema named as a built-in type is
  `<Name>Type`, and listed. `oneOf` and `anyOf` of several shapes, and an
  object of any fields, are left out and listed. Shape and name
  detection is under "Shape and name detection".
- **The events it publishes.** A Jadpo application's `x-jadpo-events`
  gives the provider `webhooks: { check: SignatureScheme.standard_webhooks
  event_id: "id" event_type: "type" }` and a `public` event in `events/`
  for each event whose payload is a component schema, named after the
  schema, its `wire_name:` the type it is named by outside, with
  `occurred_at: Instant` and `data:`, the payload as a type of its own,
  `<Event>Data`, since the body is `{"id", "type", "data"}`. An event with
  no schema of its own, the runtime's audit entry, is left out and listed,
  and so are all of them when the scheme is one the importer doesn't
  know ([Receiving its events](#receiving-its-events)).
- **A Jadpo application's document** (one whose operations carry
  `x-jadpo-changes`) is read exactly, named `v1` whatever its version: each field's type from
  `x-jadpo-constraints`, `changes:` from `x-jadpo-changes`, `idempotent:
  true` where a key keeps the response, the provider's `idempotency:` from
  `x-jadpo-idempotency`, `error_code: "error.code"`, its failures from
  `x-jadpo-failure` (named from the code, with its kind and message), no
  host (the connection gives `host:`), and no finding. Its runtime's own
  routes (`x-jadpo-generated`: the exchange, passkeys, the served
  document) are left out, and so is a route a person confirms with a
  passkey (`x-jadpo-confirm`), which no package can call. An API that signs callers in only with a
  browser session gets no credential, and a finding.
- **Importing again merges** one declaration and one member at a time:
  what the description adds is added, what both have is kept as the file
  has it, so corrections survive, and what only the file has is kept and
  listed; only `imported:` is always the description's. A file that
  doesn't read is left alone and listed.
- **A rename survives.** `imported:`'s `renamed: { Booking:
  CourierBooking }` maps a type or failure's name in the description to
  its name in code, and importing again writes it, and every name of it,
  under the name in code instead of bringing the old one back. A type the
  description adds whose file isn't there, matching a type of the folder
  the description no longer has member for member and no other, is taken
  as renamed: the importer writes its `renamed:` line and lists it to
  check.
- **The summary** says what was written where and counts what the package
  holds, lists a merge's changes, and groups what is left to check by
  what to do, each `(agent)`, with `--json` for agents.
- **Field and variant names on the wire.** A field or variant is the
  provider's name in `lower_snake_case`; where that differs (`collectAt`,
  `after-noon`, or a variant `none` written `none_value`, which no variant
  can be called), the importer writes the provider's spelling as the field's or variant's
  `wire_name:` ([Decoding](#decoding)).

> Importing Smithy, Postman, HAR and `.d.ts` isn't built yet: each is
> `toolchain.not_built_yet`.

## How provider calls are made
<!-- topic: how-provider-calls-are-made -->

This is the detail behind [Calling](#calling): which keys an operation
takes, how its input is sent, who may call it, whether it may be sent
again, and how its answer is classified and read.

- **An operation's keys.** `method:` and `path:` are required; `input:`
  is one of the package's object types, and without it the call takes
  nothing; without `output:` it gives nothing and its answer isn't read.
  `changes:` defaults to `true` for every method but `GET`, as the
  importer writes it, and `idempotent:` to `false`. `source:`, `docs:`,
  `scope:` and the flag `large_output:` are read where they are used;
  `wire_output:` and `decode:` are under "Wire encodings, decoders and
  retries". Anything else, a malformed path, a placeholder no input field is
  sent as, or a failure that isn't the package's, is
  `package.operation_invalid`.
- **How the input is sent.** Written as the package's JSON, its members
  by their spellings on the wire; each placeholder in `path:` takes the
  member of its spelling, as text, escaped, as one segment (a value that
  would leave it, empty, `.` or `..`, is a fault, and nothing is sent).
  A path may end in a fixed query, `?name=value` joined by `&`, each name
  and value plain letters, digits, `-`, `_`, `.` or `~` and never a
  placeholder, sent as written whatever the method, as Gemini's
  `streamGenerateContent?alt=sse` asks for server-sent events; a fragment,
  or a query with a placeholder, is `package.operation_invalid`. The rest
  is a `GET`'s or
  `DELETE`'s query, after a fixed one (a list as the key repeated, `none`
  left out, an object as its JSON) and every other method's body, where a field
  that is `none`, at any depth, is left out rather than sent as `null`,
  which some providers refuse. The body is written as the provider's
  `protocol:` says: `json_http` and `aws_json` its JSON; `form_http`
  form-encoded (`application/x-www-form-urlencoded`), each member's text
  as JSON writes it (a string as it is), an object's members as
  `name[member]` and a list's items as `name[0]`, `name[1]`, at any
  depth, as Stripe and every Rack, PHP and `qs` reader take them;
  `multipart_http` as parts (`multipart/form-data`), a field holding
  `Bytes`, `FileContents` or a `File` a file part of its bytes under its
  spelling (`application/octet-stream`), every other member text parts
  written as a form's are, under a boundary drawn from what the parts
  hold, so the same call is the same bytes. Every protocol's answer is
  JSON.
- **Who calls.** Only an action, of a domain the connection's `domains:`
  lists (`connection.domain_not_listed` otherwise); never a function, and
  never a test, which reaches a provider through an action with the
  provider faked. A `basic` credential is the setting's `user:password`.
- **Its failures are conditions of the call.** An operation that lists
  failures needs `attempt` or `match`. `attempt`'s arms are keyed by the
  failures' codes and name the app's failure of the same kind
  (`failure.mapping_kind`); the provider's failure becomes the app
  failure's internal cause. A code no arm maps, or one the operation
  doesn't declare, is a fault naming the operation and the code, its
  classification `internal_fault`, so a package failure never reaches an
  app's `fails` list. A `match` on the call names the package's failures,
  as a library function's.
- **Whether it may be sent again.** An operation that changes nothing is
  safe; one marked `idempotent: true` is keyed when its package has
  `idempotency:`, and safe without one (repeating it changes nothing);
  any other change is unkeyed, so one whose outcome is unknown is parked
  rather than sent again.
- **The key**, as
  [Several changing calls through a package](#several-changing-calls-through-a-package)
  uses it, is `jd1_` and 32 characters of RFC 4648
  base32 in lower case, the first 160 bits of a SHA-256 over the parts,
  each given by its length so two sets of parts never run together, and
  cut to `max_length:`. The application is its name (its folder's until
  `app.jadpo` names it); the environment the host its environment setting
  chose, `live` or `sandbox`, or the address a `host:` setting gives. In
  a route, the caller's idempotency scope and the client's
  `Idempotency-Key`, whether or not a store keeps it, or `request` and the
  request's id; in a subscriber, `delivery` and the delivery's id, but a
  sign-in email's attempt a key of its own
  ([Built-in emails](16-built-in-services.md#built-in-emails));
  anywhere else (a schedule, a test's call) a key made from the
  invocation's randomness the first time a call needs one. The step
  counts the invocation's keyed calls from 1, a delivery's attempt from 1
  wherever it runs, and an action run again after a concurrent change
  takes the same steps; the generation is 0 until a provider's
  `new_key_on:`.
- **A host's placeholder.** A host in `hosts:` may hold one
  placeholder in its host name, `"https://{project_ref}.supabase.co"`,
  naming a `Text` setting the provider declares, which fills it from what
  the connection gives (or the setting's `default:`). The value must be
  one DNS label, letters, digits and hyphens, at most 63, neither first
  nor last a hyphen, so no value moves a call to another host, port or
  path; any other value is `misconfigured`, and nothing is sent. A
  placeholder outside the host's name, two in one host, or one naming no
  `Text` setting is `package.provider_invalid`. The network report shows
  the host filled when the connection writes the value out, and as its
  pattern with the setting that fills it when a setting gives it.
- **Where it is sent.** HTTPS, or plain HTTP only to this machine
  (`localhost`, an IPv4 address in `127.0.0.0/8`, `[::1]`, the host read
  as an address, so `127.api.example.com` is elsewhere), which is how a test reaches its
  server; any other address, or a connection whose address or credential
  has no value, is `misconfigured` and logged as refused, sent to nobody.
  The call waits `timeout:` (3 seconds by default), a duration
  written out (`connection.value_invalid` otherwise). It sends `Accept:
  application/json`, the body's `Content-Type`, `User-Agent: jadpo`, the
  credential as its scheme sends it, and the key in the package's header.
  `CredentialScheme.form_field` sends it as the body's last field instead
  ([A credential in the body](#a-credential-in-the-body)). A connection
  `telemetry: { trusted_apps: }` names, another app of the
  installation, is sent `traceparent` too, naming the call's span; no
  other provider is sent any trace context
  ([Jadpo's own calls to the apps it trusts](16-built-in-services.md#jadpos-own-calls-to-the-apps-it-trusts)).
  A `credential:` naming a scheme other than `CredentialScheme.bearer`,
  `.header`, `.basic`, `.aws_sigv4` and `.form_field` is
  `package.provider_invalid`.
- **The package driver** is one driver for every package connection,
  over the fetch its host gives. Natively that is an HTTP/1.1 client on
  the worker's thread, with its connections kept per host, checking the
  certificate and the host against Mozilla's roots for HTTPS. It
  classifies what came back: a `2xx` as sent, unless
  `failed_when:` marks it, then the code at `error_code:`; a redirect
  `misconfigured`, and a `401` or `403` as the credential's source says:
  `misconfigured` for a setting's, the connection's for every call; `408`, `429` or the package's `in_use:`
  code `unavailable`; any other `4xx` the operation's failure its status
  and the text at `error_code:` match, the most specific first
  ([A provider's failures](#a-providers-failures)), a fault when none
  does; a `5xx`, no answer in time, a connection broken
  once the request had left, or an answer over 10 MiB as an answer that
  may have acted, which is `unavailable` for a keyed or safe call and
  `outcome_unknown` for an unkeyed one; a request that never left
  `unavailable`. `reused:` is a code like any other, so a key sent with a
  different request is a fault.
- **The provider's request ID.** When the package names
  `request_id_header:`, the ID an answer carries there is kept on the
  call's span as `jadpo.provider.request_id`, whatever the answer was, so
  a failed call can be named to the provider's support. One that isn't 1
  to 128 visible characters with no spaces, or comes in two lines, is
  refused and not kept
  ([Trace context and request IDs from outside](16-built-in-services.md#trace-context-and-request-ids-from-outside)).
- **The answer** is kept as sent on a recording, and decoded again by the
  build that replays it. It is read from `output_at:` (nothing there is a
  fault) with its output type's codec, every field it declares decoded as
  it arrives; members the package's types don't declare are left out, so
  a provider adding fields breaks nothing. Only the fields code reads
  are decoded ("Wire encodings, decoders and retries"), so a changed
  field nobody reads breaks nothing either. A value that doesn't decode is a fault
  naming the operation, the field and the rule, never the value.
- **`wire_name:`** goes in a field's block and in an enum variant's block;
  a variant whose block holds only `wire_name:` carries no data, and one
  with data is tagged with its spelling. It is the spelling wherever the
  type's JSON is written or read: a provider's request and answer,
  `json.read` and `json.write`, an event's payload. Only a provider
  package's types give one, never empty, never the name itself, and never
  two members of one type under one spelling (`package.wire_name_invalid`).
- **A package's object types are built through its name**,
  `AcmeCouriers.CreateBooking { ... }`, as its other types are written.


> OAuth client credentials, a further scheme, waits for an app that needs
> it and a page saying how its token is fetched and kept.

## Wire encodings, decoders and retries
<!-- topic: wire-encodings-decoders-and-retries -->

This is the detail behind [Decoding](#decoding) and
[Calling](#calling): the encodings a provider's fields can be sent in, a
package's own decoders, which fields are decoded, and how `retry:` and
`timed_out:` work.

- **The built-in encodings** are sixteen, by these names: `unix_seconds`
  and `unix_milliseconds` (an `Instant` as a number), `iso_8601` (an
  `Instant` with any offset from UTC, which the contract refuses, since it
  writes only `Z`), `day_month_year` (a `CalendarDate`, the encoding
  [Background work](12-jobs-and-events.md) and the
  [Standard library](19-standard-library.md) name for file rows, here
  built for providers), `hours_minutes` (a `LocalTime` to the minute,
  which the contract refuses, since it writes the seconds), `seconds` and
  `milliseconds` (a `Duration` as a number), `text` and `number` (a value
  as text or as a JSON number: an `Int` or a `Decimal`, a quantity in the
  unit `unit:` names, `Money` in major units in the one currency its type
  fixes, or a `Bool`), `percent` and `decimal_fraction` (a `Percentage` as
  a number of percent or as its fraction), `comma_separated` (a list of
  single values), `base64` (`Text` as the Base64 of its UTF-8),
  `json_text` (any value's JSON in a string), `minor_units` (`Money` in
  the one currency its type's `currency:` fixes, which `Wire.minor_units`
  needs) and `xml_text` (a value as its XML element's text). `number`
  keeps an `Int`'s or a `Decimal`'s digits as written both ways. The
  contract writes a `Decimal` as text and reads no number for one, so
  without `number` a provider sending `2.50` could not be read at all,
  not even by a package's own decoder.
- **How the newer encodings read and write.**
  `unix_seconds` reads a fraction of a second, kept to the millisecond an
  `Instant` holds, any finer places dropped toward the earlier time, and
  writes whole seconds as it always has. `seconds` reads up to three
  places, any more the fault `format`, and writes only the places a value
  needs; `milliseconds` reads and writes a whole number. `hours_minutes`
  reads two digits, `:` and two digits, `00:00` to `23:59`; writing a time
  whose seconds aren't zero is the fault `hours_minutes` when the call is
  sent, since the minute would lose them. `number` on a `Bool` reads only
  `0` and `1`, and `text` only `true` and `false`, in any case; anything
  else is the fault `format`. `percent` and `decimal_fraction` read every
  place exactly and write no trailing zeros. A quantity and money in
  major units read and write as
  [A quantity in a named unit](#a-quantity-in-a-named-unit-unit) and
  [Money in major units](#money-in-major-units) say. Each checks the
  field's type's rules on the value it reads, a value outside them a
  fault naming the rule.
- **Where they apply.** On the provider's wire only: a call's input, its
  answer and a webhook's event. `json.write`, a route's answer
  and an event's payload write the field as the contract writes its
  type, so an app's clients never see a provider's encoding, where a
  field's `wire_name:` is its spelling everywhere. In the
  plan a field that says how it is sent has a codec of its own, holding
  its type's contract codec and how the provider sends it.
- **What each refuses.** `wire:` holds `Wire.<name>` naming one of the
  sixteen, on a field of a type that encoding holds; outside a provider
  package, beside `decode:` or `encode:`, or naming anything else, it is
  `package.wire_invalid`. So is `number` or `text` on a quantity without
  `unit:`, or on money whose type doesn't fix its currency, and a `unit:`
  naming another kind's unit, beside any other encoding, or on a field
  that isn't a quantity. A value the provider sends that its encoding
  can't read is a fault naming the operation, the field and the rule
  (`type`, `format`, `max` for an instant past the years an `Instant`
  holds, `too_many_places` for money with more places than its currency
  has), and a list item holding a comma, which `comma_separated` would
  split, is the fault `comma_separated` when the call is sent.
- **A field's own functions.** `decode:` and `encode:` come together,
  each `library.function` in the package's own `libraries/`, internal or
  public. `decode:` takes one value, the field as the provider sends it,
  and gives the field's type; it may fail, which is a fault. `encode:`
  takes the field's type and gives what `decode:` takes, and may not
  fail. Either named but not the package's, or of another shape, is
  `package.wire_invalid`; they count as the functions' use. That the
  pair round-trips, and that they read every recording, is checked under
  "Recordings".
- **An operation's whole decoder.** `wire_output:` and `decode:` come
  together, with `output:` (`package.operation_invalid` otherwise):
  `decode:` takes the `wire_output:` type and gives the `output:` type.
  The answer is read from `output_at:` as `wire_output:`, its own
  fields' encodings applied, and given whole to `decode:`.
- **Run at the call's site.** The runtime asks the executor to run each
  package function where the call is made; a
  field decoder that fails is the problem `decode` on that field, and an
  operation's decoder that fails names how it ended (its failure's code
  or its fault's classification), never a value.
- **Only the fields read.** Worked out per call site from its action's
  body: when the call's value, or its `attempt`'s, is a variable's and
  every use of that variable is a field read, only those top-level fields
  are decoded and checked; the others hold `none`, which no code can
  read. Fields inside a read field are decoded with it. Rules across the
  type's fields are checked only when every field is read. An operation
  decoded whole is read whole.
- **Numbers as written.** An answer is parsed with Jadpo's own reader,
  so a number keeps the digits the provider wrote and an
  answer naming a member twice isn't JSON; a request's body and query
  are written with each number's digits as the input's codec wrote them.
- **`retry:`** takes `attempts:`, 1 to 10, and `within:`, a duration up
  to 5 minutes, each defaulting to 3 and 30 seconds;
  `connection.value_invalid` otherwise. A call is sent again when it
  never left or the provider said it did nothing (`408`, `429`, its
  `in_use:` code), whatever it changes, and when it may have acted (a
  server's error, no whole answer, no answer in time) only if it changes
  nothing or takes its key, under the same key. Waits are 200
  milliseconds doubled before each further attempt, drawn evenly from
  zero (full jitter, from the host's randomness), or a `408` or `429`'s
  `Retry-After` in seconds; a wait past `within:` stops the retrying. A
  host with no timer, as a test's, sends again at once and measures
  nothing. Each attempt goes through the capability seam and is logged,
  recorded and replayed as a call of its own.
- **`timed_out:`** The driver tells an answer that didn't come within
  `timeout:` apart from other missing answers. Where
  the call's `attempt` maps `timed_out:` and the operation is safe to
  send again, the last attempt's timeout is the runtime's `timed_out`
  failure (kind `timed_out`, 504), mapped to the app's failure with it
  as the cause; anywhere else it is `unavailable` or `outcome_unknown`,
  as "How provider calls are made" says. `timed_out:` on an operation that changes something without
  a key is `failure.unknown_mapping`, to a failure that isn't
  `unavailable` `failure.mapping_kind`; an operation listing no failures
  may still be attempted for `timed_out:` alone.
- **What reviewers see.** The package's surface writes an operation's
  `wire_output X decode Y`, so the answer as sent shows beside its
  output, and `jadpo package show` gives it as "sent as"; the manifest
  gives a field's `wire`.

## Fakes and the development call log
<!-- topic: fakes-and-the-development-call-log -->

This is the detail behind [Tests and fakes](#tests-and-fakes) and
[Provider calls in development](#provider-calls-in-development): what a
fake answers, how a script is used, and what the call log keeps.

- **One fake per test, in every provider connection's place.** The test
  host gives a package's fake for
  each connection to a provider package, so a subscriber's call between
  the test's steps answers from the same script. An unscripted call
  answers with the operation's generated default.
- **The generated default** is the value of the operation's output type a
  provider would send, keeping its rules where a simple value can: text
  of its least length (`example` where that fits), a number at its least,
  the first plain variant, empty lists and maps, `null` for what is
  optional, the invocation's clock for an instant and its date, a fresh
  UUID. It is written as the provider sends it, its `wire_name:`
  spellings and `output_at:` envelope included, and read back through the
  operation's decoding, so a type whose rules no such value keeps (a
  pattern, say) faults where it is read, naming the field and the rule,
  and the test scripts it instead.
- **A scripted answer** is a value of the operation's output type, written
  and read back the same way; one of its failures, by its code; or a
  condition: `unavailable`, `lost` (the request went and no answer came:
  `outcome_unknown` for an unkeyed change, `unavailable` otherwise),
  `in_use` (the provider's key still in use) or `misconfigured`. A bare name is only a code or a condition, never
  a constant; an operation is scripted once, with at least one answer
  (`semantic.fake_invalid`). `fakes:` sits among the test's settings, and
  its answers are given to the fake before the test's first statement.
- **A script's use.** Each call of a scripted operation takes its next
  answer; a call past the last gets the generated default and fails the
  test as `test.fake_exhausted`, which reports in place of whatever the
  test went on to fail with, being the first thing that went wrong. Answers
  left fail a test that otherwise passed as `test.fake_unused`. Both name
  the operation, at its first scripted answer.
- **`jadpo dev`** gives every provider connection of the program it runs
  one driver: the sandbox, through the package driver, for what is
  let through; otherwise the fake, answering what `jadpo calls script`
  scripted, then the generated default. A provider connection's
  credential, environment or address setting that no variable or default
  gives gets a stand-in, so the app starts; such a connection stays faked
  whatever `sandbox:` says, and `jadpo dev` names the variables to set.
  Its environment set to `live` refuses to start, or to reload a save,
  with `cli.dev_start_failed` naming the variable and `--fake`. The
  session's `--sandbox` takes `connection.resource.operation` or
  `connection.resource`, and `--fake` a connection, each checked
  (`cli.dev_arguments`).
- **`development: { sandbox: }`** takes only `sandbox:`, a list of
  `resource.operation` and `resource` names, each once, each one of the
  package's public operations or resources (`connection.key_invalid`,
  `connection.value_invalid`).
- **Scripting by hand.** `jadpo calls script <operation> <answer>` takes
  an operation as the code calls it and one of its failures' codes or a
  condition, checked against the project's plan; a value can't be given on
  the command line. Each answer waits as a file of its own under
  `build/dev/script/`, oldest first, and the call that takes it removes
  it, so each answers one call, whichever worker makes it.
- **The call log** is `build/dev/calls.jsonl`, one call a line: its id
  (`call_31`, counted on from the last the log holds), when it went out,
  its connection and operation, its source (`generated`, `scripted`,
  `sandbox` and `recording`), its request's id, how long it
  took, the request as made (method, address and body, never its headers,
  which hold the credential) and the answer as sent or generated, and how
  it ended with a failure's code. It keeps the last 500 calls. A call
  `retry:` sends again is one
  entry, its last attempt's, where the invocation's own log
  keeps each attempt. Only provider calls are logged, a host's other capabilities'
  calls (files) are not, and a delivery's or a schedule's call has no
  request. Each request's line in `jadpo dev` lists its calls, and its
  `--json` event gives them.

> The timelines the call log would keep beside its calls aren't built
> yet.


## Shape and name detection
<!-- topic: shape-and-name-detection -->

This is the detail behind layers 2, 3 and 6 of
[Mapping imported types to standard types](#mapping-imported-types-to-standard-types),
for fields: how a provider's fields that together make a standard type,
such as an amount and a currency, are read as that type, and which
fields the importer asks you to check. Layers 4 and 5 are under
[The scoped review and unconfirmed operations](#the-scoped-review-and-unconfirmed-operations).

- **How a provider's shape is decoded at the edge: `wire_parts:`.**
  Stripe's `amount: 1050, currency: "gbp"` decodes to `Money`, and no
  other decoding could do it: `wire:` and `decode:`
  read one member, and `Wire.minor_units` needs one fixed currency. A
  field's `wire_parts:` names, for each part of its standard type, the
  member of the object holding the field it is read from and written to;
  the field has no member of its own on the provider's wire, and is
  written as the contract writes it everywhere else. It is for the
  standard types made of named parts (`Money`'s `amount` and `currency`,
  `InstantRange`'s `start` and `end`, and the others sent as an object of
  members) and a `Point`, by `latitude` and `longitude`, which GeoJSON
  sends as a pair. Every part is spelled, as text, once
  (`package.wire_invalid`), never beside `wire:`, `decode:` or `encode:`.
  Fields may share a part's member, as a charge's amounts share its
  currency, but a field of its own can't take one
  (`package.wire_name_invalid`); written, two values that share a member
  and differ stop the call as one that doesn't encode, naming the member.
  None of a field's members sent is `none` where the field may be; some
  missing is a fault naming each. It follows `wire_name:`'s shape.
- **What the importer maps by shape.** Only what the shapes
  `type.standard_exists` matches name, and only where nothing is guessed
  but the units: a whole number named as `Money`'s amount (`amount`,
  `value`, `cents`, `pence`, `minor`, `amount_minor`) beside a currency
  (`currency`, `currency_code`) of the same optionality is `Money` read
  from both, the currency's field and its own enumeration gone; a
  latitude beside a longitude (`lat`, `lng`, `lon`) of the same
  optionality is a `Point` named `location` (`position` or `point` where
  that is taken). An object that is only an amount in whole numbers and a
  currency, or only a `start` and an `end` that are instants, each
  required and spelled as the contract spells it, is `Money` or
  `InstantRange` wherever it is used, and isn't declared, since nothing
  needs decoding. Any other object of a standard shape is left to
  `type.standard_exists`, whose swap needs a decoding an agent writes.
- **What it leaves to check: `package.standard_candidate`.** A whole
  number named like a time (`created`, `updated`, `deleted`, `expires`,
  `timestamp`, `time`, or ending `_at`, `_time` or `_timestamp`) may be an
  `Instant` sent as seconds or milliseconds; one named like an amount
  (`amount_` or `_amount` besides the shape's names) beside a currency
  may be `Money`; neither is swapped, since only the documentation says
  which. Each is a declinable error on the field, in a provider package's
  public objects, until it says how it is sent or is declined with a
  reason; so is a latitude beside a longitude that isn't mapped. A number
  named like a time that is text (`"2026-10-20"`) isn't flagged: the page
  names whole numbers, and a format says when text is a time.
- **Text that is personal data.** `Text` in a provider package's public
  object, or a list of it, is flagged by its name, since only the names
  say what it is:
  - in an email's object, one with a `subject`, `cc` or `bcc`, a `to`,
    `from`, `cc`, `bcc` or `reply_to` may be an `Email`, or an
    `EmailWithName` where the provider shows a name with the address,
    which then needs `decode:` and `encode:` when the provider sends both
    as one text (`Mary Somerville <mary@example.com>`);
  - text named like an email address (`email`, `email_address`, or
    ending `_email`) may be an `Email`; like a first name (`first_name`,
    `given_name`, `forename`) a `GivenName`; like a surname (`last_name`,
    `family_name`, `surname`) a `FamilyName`; like a phone number
    (`phone`, `phone_number`, `telephone`, `msisdn`, or ending `_phone`)
    a `PhoneNumber`; those names may also end the field's own
    (`customer_email`, `billing_phone`);
  - free text may hold anything a person writes, so it is marked
    `personal:` with the category it may hold: an email's `subject`,
    `html`, `text` or `body`, a message's `content` or `text` beside its
    `role`, a prompt's `prompt`, `system` or `instructions` beside its
    `model`, and a whole name as one text (`full_name`), which no standard
    type holds, since a `PersonName` keeps its parts apart.

  A field already marked `personal:`, of another type, or that says how it
  is sent is never one, and a `to` or `from` in an object that isn't an
  email's, such as a currency conversion's, isn't flagged. Each is
  declinable as the numbers are. An installed package's text is its
  publisher's to check, so it isn't flagged in an app that installed it,
  and a decline in its files is never called unused there. Swapping or marking it lets the package's
  facts list what it sends as personal data.
- **Fakes.** A generated default answer writes a field's parts as their
  members, and a `Money` as the contract sends one, a whole number of
  minor units in the currency its type fixes or `GBP`.
- **The summary.** The status grid counts the fields mapped `by format`
  and `by shape`; "Mapped by shape" lists each shape mapping and how it is
  read, since each is a judgement, where a format's is only counted; each
  guess is under "To check" with its `(agent)` step. `--json` gives every
  mapping as `mapped`, with `at`, `standard`, `by` and the members it is
  read `from`.

The import's own output, for a payment provider's document:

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

(The provider's two findings, its sandbox host and its failures, are left
out above.)

## Recordings
<!-- topic: recordings -->

A recording is a provider's answer to one operation, its plain values
replaced by placeholders, kept in the package as
`recordings/<resource>.<operation>.json` so its decoding can be checked
without calling the provider. This is what a recording keeps,
how it is checked and how you make one.

- **What a recording keeps.** The answer as the provider sent it, only
  along `output_at:`'s path and only the members the operation's output
  type declares, written with two spaces of indentation and members in
  name order. Each text or number the type reads as a plain value is a
  placeholder naming its built-in type in braces, `"{Text}"`,
  `"{Instant}"`, `"{Int}"`, so no personal data or account detail from
  the sandbox is committed. Kept as sent: booleans and `null`, an enum's
  spellings and a map's keys, which say nothing about anyone; a field in
  a built-in encoding or with the package's own `decode:` and `encode:`,
  and the whole answer of an operation with `wire_output:`, which its
  decoders exist to read, numbers with their digits as written; the
  members a field's `wire_parts:` names, as sent for the same reason;
  and a value whose type's rules no generated value keeps (a pattern),
  which a placeholder couldn't stand in for.
- **Filling a placeholder** gives a generated value of the type at its
  place, as the fake's generated default makes one: the
  invocation's clock, a fresh UUID. Members a hand-written recording adds
  beyond the type are left as they are and ignored by decoding.
- **Which recordings `jadpo test` reads.** Every
  `recordings/<resource>.<operation>.json` of the app's own integrations
  in `shared/providers/`, connected or not; an installed package's were
  read when it was published, and its files are held to its digest. Each
  is a test of a fifth kind, `recording`
  ([Kinds of test](13-testing.md#kinds-of-test)), named
  `<resource>.<operation>'s recording decodes`, run alone by its file;
  it reads the whole output, never only the fields code reads. A
  recording named after no operation of its package fails it too.
- **Round trips** are checked on what a recording holds: each field's
  `decode:` over the value recorded, then its `encode:` over what that
  gave, which must be the value recorded (`test.round_trip_failed`,
  showing both). Built-in encodings round-trip by construction.
- **The publishing bar** counts the recordings as its `decoders` row,
  apart from the package's own tests, and shows each failure's report.
- **`jadpo dev`** answers an unscripted call from its operation's
  recording where its package keeps one, the generated default
  otherwise; a script still comes first. Tests keep the generated
  default, so a test never depends on a recording.
- **`jadpo package record <connection> <resource>.<operation>`** runs in
  an app, through one of its connections, since a package alone has no
  credential or sandbox to call. It records into the app's own
  integration, or into a linked package's checkout, and refuses an
  installed package (`recording.refused`), whose files its digest holds.
  The operation's input is `--input`, JSON as a route's body is written,
  required when the operation takes one. It refuses before sending
  anything a connection whose environment setting chooses `live`, one
  whose credential, environment or address nothing sets (the stand-in
  `jadpo dev` gives it would reach nobody), and one with no address. A
  keyed operation takes a key derived as any call's
  ([Several changing calls through a package](#several-changing-calls-through-a-package)),
  from a scope of its own and this run's randomness, so recording again
  is a new request. A refusal, no answer, or an answer that doesn't
  decode leaves the file as it was.
- **An operation with no `output:`** has its output type written from
  the sandbox's answer before it is recorded, the answer along
  `output_at:` read as the JSON Schema it shows and that schema as the
  importer reads an operation's lowest `2xx` answer: an object
  `<Resource><Operation>Output` (`BookingsCreateOutput`), each object
  inside it `<Parent><Field>` and a list's items `<Parent>Element`, every
  member it sent `lower_snake_case` with the provider's spelling as
  `wire_name:`, each type `public` in its own file in `types/`, with the
  importer's exact mappings and its shapes and findings ("Shape and
  name detection"). A name the package already gives a type, a failure
  or a file in `types/` is never taken. The operation gets `output:`
  after its `input:`, or its `path:`. One answer says less than a
  description, so what it only suggests is written the safe way and
  listed under "To check": text written as an instant, a calendar date
  or a UUID is read as `Instant`, `CalendarDate` or `Uuid`; a member sent
  as `null` is optional `Text`; an empty list's items are `Text`; a list
  member some items lack is optional; and a list whose items differ in
  kind is left out. The new types start unreviewed. An answer no type
  can be written from (`null`, or a list of several kinds) writes and
  records nothing (`recording.failed`), and so does one the types
  written can't read: each file is put back as it was. Judgement calls
  `jadpo check` makes in the types written (`package.standard_candidate`)
  don't stop the recording; `check` shows them.

> Recording an operation with no `output:`:
>
> ```text
> $ jadpo package record couriers bookings.create --input '{"postcode": "N1 9GU"}'
> ✓ Recorded `couriers.bookings.create` from the sandbox
>     sent    POST https://sandbox.acme-couriers.example/v1/bookings
>     output  written from the answer, 1 type
>     answer  decodes as BookingsCreateOutput
>     values  4 placeholders
>     file    shared/providers/acme_couriers/v1/recordings/bookings.create.json
>
> Written from the answer
>   shared/providers/acme_couriers/v1/resources/bookings.jadpo
>   shared/providers/acme_couriers/v1/types/bookings_create_output.jadpo
>
> To check
>   Read as `Instant` from how its value is written: check the provider's
>   documentation, then keep it or make it `Text` (agent)
>     BookingsCreateOutput.collect_at
>
>   Sent as `null`, so written as optional `Text`: check its type against the
>   provider's documentation (agent)
>     BookingsCreateOutput.note
>
> ✓ operation recorded  AcmeCouriers.v1 bookings.create · confirmed · 1 type written · 2 to check
>
> → jadpo check  shows what to review in the types written
> ```

## The scoped review and unconfirmed operations
<!-- topic: the-scoped-review-and-unconfirmed-operations -->

This is the detail behind layers 4 and 5 of
[Mapping imported types to standard types](#mapping-imported-types-to-standard-types):
which imported types you review, how a review is marked, and which calls
still need a recording to confirm them.

- **Where a review is marked: `reviewed:` in `imported:`.** It is a list in
  `provider.jadpo`'s `imported:`, beside the description it reviews,
  written by the agent like any source and kept in review's diff; each
  entry is one of the package's own types, in its `types/`, once
  (`package.provider_invalid`), and `imported:` holds only `file:`,
  `digest:`, `reviewed:` and `renamed:`. A package with no `imported:` was written by
  hand, and lists its reviewed types in `provider { }`'s own `reviewed:`;
  one beside `imported:` is `package.provider_invalid`, since the list
  belongs in it. Every type starts unreviewed, a Jadpo application's exact
  import included: the page makes no exception.
- **What is in scope.** The package's own types each called operation's
  `input:`, `output:` and `wire_output:` reach, through fields, list,
  set and map items, `?`, payload variants and the type a refinement is
  built on; failures, whose codes and messages aren't a decoding, are
  left out. A call is any provider call in an action outside a
  `.test.jadpo` file. The scope is worked out from the calls on every
  check, so it grows, and shrinks, with them.
- **Only the app's own integrations.** The review and the unconfirmed
  operations cover the packages in `shared/providers/`, which an import
  writes and `jadpo package record` records into. An installed package
  was reviewed and recorded by its publisher, its files held to its
  digest, and its surface already says which operations are `confirmed`,
  so listing its calls would name a step the app can't take.
- **Not a finding in an app.** A type to review and a call to confirm stop
  nothing in an app's own integration: the page lets an unreviewed type
  ship, for `jadpo approval` to show, and allows unconfirmed operations in
  every build. `jadpo check` shows both
  only once it passes, after the errors would be, and counts them, muted,
  in its footer; while it has errors those come first.
- **Recorded for `jadpo approval`.** `jadpo check` writes
  `build/report/providers.md` and `.json` once the connections read
  cleanly and the app has an integration of its own: per package, each
  call and whether a recording confirms it, and each type in scope and
  whether it is reviewed, rows in name order for small diffs.
- **Required to publish.** The publishing bar's `reviewed` row holds a
  provider package to every one of its public types, since any of them
  reaches an app that installs it, whatever that app calls. Each public
  type not in `reviewed:` is `publish.type_unreviewed`, and the row fails;
  `--json` gives the row's detail whole, naming each type and the step,
  for the registry's page of a refused release. A library has no row.
- **Importing again.** `reviewed:` is kept, as the agent's correction, but
  a type the description adds a member to is new to review: it leaves
  the list, and the summary shows it under "To review again". A type
  whose description changed where the file kept its own version is still
  as reviewed.
- **The import's summary** ends with "To review": the page's one
  instruction, then the types the app's calls reach still to review, or,
  while the app calls none of the package's operations, when the review
  starts; then "Not yet confirmed" with the calls no recording confirms.
  `--json` gives them as `review` and `again`.

## How webhooks are received
<!-- topic: how-webhooks-are-received -->

This is the detail behind [Webhooks as events](#webhooks-as-events): the
generated route, how each signature scheme is checked, and how an event
is read and kept once. Replies, handshakes and the further schemes are
under
[Webhook replies, handshakes and further signature schemes](#webhook-replies-handshakes-and-further-signature-schemes),
and queues under [How queues are received](#how-queues-are-received).

- **Where the route is.** `POST <prefix>/<connection>`, the prefix the
  app's `webhooks` API declares, or `/webhooks` when it declares none, in
  which case the routes belong to no declared API and have no record or
  OpenAPI document of their own; `jadpo routes` lists them under
  `webhooks  /webhooks`. In a declared `webhooks` API each is in its record
  (`generated webhook`, its connection, `authentication signature`,
  `status 204`) and its OpenAPI document. The path changes only with the
  API's prefix. Any method is the runtime's at that path (`OPTIONS` and
  `405` with `Allow: OPTIONS, POST`), so an app route there is
  `route.path_overlap`.
- **The signature.** Checked over the raw body with the connection's
  secret, and the value it replaced while a deployment rotates it, every
  candidate compared in constant time. `stripe`: `Stripe-Signature:
  t=<seconds>,v1=<hex>`, each `v1` tried, over `<t>.<body>` under the
  secret as written. `standard_webhooks`: `webhook-id`,
  `webhook-timestamp` and `webhook-signature` (or Svix's `svix-` headers),
  each `v1,<base64>` tried, over `<id>.<timestamp>.<body>` under the Base64
  after the secret's `whsec_` (the secret as written when it has none).
  `hmac_sha256`: the body's HMAC in the header `header:` names, as 64 hex
  digits or Base64, with or without `sha256=`; it signs no time, so its age
  isn't checked. `basic`: `Authorization: Basic` against the secret as
  `user:password`. A signed time more than five minutes from the host's
  clock, either way, is refused. Any refusal is `401 unauthenticated`,
  "The webhook's signature doesn't match.", saying nothing of why; the
  host's log line says (`unsigned`, `stale`, `mismatch`, `no secret`).
- **Reading the body.** It is JSON (`400 invalid_request` otherwise). The
  event's id is the text or whole number at `event_id:`, its type the text
  at `event_type:` (`400` when either is missing). A type the package
  declares no event for is answered `204` and not kept, since a provider
  sends every type the account subscribes to. The event's fields are read
  from the body's root with its type's codec on the provider's wire, its
  `wire_name:` and `wire:` spellings included, every member it doesn't
  declare left out; a field the package's own `decode:` reads is decoded
  by it as the request is answered, and a reply's field its `encode:`
  writes is written by it. A body it doesn't read is `422 invalid_input`,
  each problem by the provider's field (`decode` for a value its decoder
  refused), so the provider keeps it and sends it again once the package
  is fixed.
- **`occurred_at`.** Every event of a package with `webhooks:` declares
  `occurred_at: Instant`, with no `wire_name:` or `wire:`
  (`package.wire_invalid`), and the runtime fills it, whatever the body
  holds of that name: from the place `webhooks: { occurred_at: }` names (a
  whole number of seconds since 1970, or RFC 3339 text; `400` when it holds
  neither), else the signature's time, else when the request arrived. Each
  event names the type its provider sends with a text `wire_name:`, no two
  of one package alike (`package.wire_name_invalid`). An app's own event
  gives `wire_name:` for a queue ("How queues are received").
- **Keeping it once.** In one read-committed transaction in the events'
  store, the provider's id is recorded under `webhook <connection>` in
  `jadpo_received_events`, then the event's outbox row and a delivery for
  each subscriber are written, as an action's events are (its trace the
  request's own, linked to any `traceparent` it brought, since a provider
  is never a trusted caller; depth 0; `within:` counted from arrival).
  The provider's request ID, from the header `webhooks: {
  request_id_header: }` names, is kept on the request's root span once
  the signature checks, and refused as any outside ID is when it isn't one
  ([Trace context and request IDs from outside](16-built-in-services.md#trace-context-and-request-ids-from-outside)). An id already recorded is a repeat: answered `204` as the
  first was, nothing kept. The tick deletes ids received more than 30 days
  ago, longer than any provider retries. A store that can't be reached is
  `503 unavailable`, nothing kept, so the provider sends it again.
- **The store.** `events: { store: }`, or the only store that holds the
  app's records; with none, or several and none named, the connection's
  `secret:` is `event.store_required`. `jadpo_received_events` is in that
  store's migration only when some connection receives webhooks.
- **The connection.** `webhooks:` takes `secret:`, a secret setting
  (`connection.value_invalid` otherwise, `connection.key_missing` when it
  is left out), and `replies:` ("Webhook replies, handshakes and further signature
  schemes"); given to a package whose
  provider declares no `webhooks:` it is
  `connection.key_invalid`. A package with `webhooks:` and no connection
  giving a secret receives nothing.
- **What answers.** Every request is answered once it is kept or dropped:
  `204` with no body, deliveries running after the response. An event
  whose payload is over 64 KB, every event's limit
  ([Limits and runtime faults](12-jobs-and-events.md#limits-and-runtime-faults)),
  is `413 request_too_large`. It is counted
  against its address's rate limit, whatever credential it carries. A
  non-public package event is kept and reaches no subscriber, subscribing
  to one being `package.not_public`; the package's own subscribers hear
  it ("Package subscribers and recipes in `sample/`").


## The Cloudflare Queues driver
<!-- topic: the-cloudflare-queues-driver -->

Use the Cloudflare Queues driver to receive a Cloudflare queue in an app
deployed to Workers, or to publish your events to one. Cloudflare pushes
each batch of messages to the Worker, and each message becomes its event
for your subscribers, as with any queue ([Queues](#queues)):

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

- **The connection.** `driver: Driver.cloudflare_queues` names one queue
  by `queue:`, its name in Cloudflare, and `dead_letter_queue:`, another
  queue Cloudflare moves a message to once its retries are spent, so none
  is dropped: both required, both written out, since the consumer is
  written into the Wrangler file when the app is built, each lowercase
  letters, digits and dashes, starting and ending with a letter or digit,
  at most 63 characters (Jadpo's own form, since Wrangler checks no queue
  name and takes any text). The two differ, and no two
  connections name one queue. It takes no `domains:`, since nothing but
  `receiving:` and `publishing:` use it, and reaches no host, so the
  network report lists none. Problems are `connection.key_missing`, `connection.key_invalid`
  and `connection.value_invalid`; `receiving:` takes it as it takes a
  package's connection.
- **A batch.** The Workers host's queue consumer, the Worker's `queue`,
  starts the isolate as `fetch` does and hands each batch to the
  runtime's seam: the queue's name and each
  message's body, as text (a text body as sent, bytes as UTF-8 with an
  invalid sequence replaced, so it parks as unreadable, any other as its
  JSON), with the times it was handed over. An isolate that can't start,
  or whose stores aren't current, retries each message after the delay
  its attempts give, keeping nothing. Each message is read and kept as the
  tick keeps a fetched one ("How queues are received"), and answered in the
  batch's order: acknowledged once its event and id commit, as a repeat,
  or once parked; retried when the store can't take it now, after 10
  seconds doubled for each earlier attempt, at most an hour; Cloudflare kept
  to that, the gaps between retries measuring 10.9, 20.9 and 40.7 seconds
  (measured once, from one location (London, LHR), on 2026-11-04). The host
  answers each message on its own, never the batch whole, then runs the
  kept events' deliveries after answering, in `waitUntil` and handed on
  past its 30 seconds. Each batch with a message retried logs
  `queue.retried` with the queue's name, how many and a code
  (`not_started`, `not_received`, `store_unavailable`), never a body. A
  batch from a queue the program doesn't receive is retried whole.
- **The tick.** Nothing is fetched from a queue Cloudflare pushes; the
  tick still reads again the parked messages an operator retried with
  `jadpo deliveries retry`, as for any queue.
- **Long retries and the dead-letter queue.** Every message the consumer retries is one the Worker can't take yet:
  its isolate hasn't started, its stores are behind while a deploy
  migrates them, or the store is unavailable; one it can read and can't
  keep is parked, not retried. The delay doubles up to an hour and the consumer has 30
  retries, about 22 hours: long enough to outlast a deploy's migration,
  and short enough that the message reaches the dead-letter queue inside
  the 24 hours a queue keeps a message on Workers' Free plan (4 days by
  default on a paid one, at most 14), every value within Cloudflare's
  limits (100 retries, a delay of at most 24 hours). The Worker consumes
  the dead-letter queue too: each message it hands back is parked whole
  in `jadpo_parked_messages` as `dead_lettered`, with its id and its
  event when they can be read and no event kept, and acknowledged, so
  `jadpo deliveries` lists it and `retry` has the next tick read it again
  with the build running then; one the store can't park now is retried
  on the same schedule, 100 times, since a message whose retries are
  spent there is gone. So one queue's dead-letter queue is no other
  connection's queue or dead-letter queue (`connection.value_invalid`).
  A message whose `retry()` throws isn't acknowledged by default: the
  handler throws once every message is answered, so Cloudflare hands
  again each one not acknowledged.
- **The Wrangler file.** Each such queue is a consumer under `queues: {
  consumers: [] }`: its `queue`, `max_batch_size` 10 (as many as one
  receive asks a package's queue for), `max_batch_timeout` 5 seconds,
  `max_retries` 30 and its `dead_letter_queue`; and
  the dead-letter queue is a consumer too, with the same batch, 100
  retries, Cloudflare's most, and no dead-letter queue of its own. The
  setting names are Wrangler's own: `jadpo build` writes them into the
  Wrangler file as JSON, and Wrangler's `deploy --dry-run` accepts it
  without a warning.
- **Publishing to a queue.** A connection `publishing:` names gives
  `queue:` alone, since whatever consumes the queue owns its dead-letter
  queue (`connection.key_invalid` for a `dead_letter_queue:`), and the
  Worker sends each event it publishes there after the commit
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

  Its producer is written into the Wrangler file under `queues: {
  producers: [] }`, its `queue` and its `binding`, the connection's name
  in capitals (`PARTNER_QUEUE`), as a rate-limiting binding is named; the
  Worker calls `send()` on that binding with the event's JSON, content
  type `json`, which settles once Cloudflare has written the message. A
  queue the app receives is never one it publishes to
  (`publishing.invalid`), since its messages would come back as the app's
  own events, and no two connections name one queue. A native deployable
  that runs `Trigger.subscribers`, where published events are delivered,
  is refused the driver ([Targets](#targets)); a native server publishes
  to a Cloudflare queue through a package over its HTTP API instead.
- **Natively.** A server off Workers can't receive the binding: it reads
  no message from the queue, only the parked ones an operator retried.
  A native deployable that runs `Trigger.subscribers`, where the app's
  queues are received, is refused the driver ([Targets](#targets)); a
  native server reads a Cloudflare queue through a package over its HTTP
  pull API instead.

## The Kafka driver
<!-- topic: the-kafka-driver -->

Use the Kafka driver to receive a Kafka topic as events, or to publish
your app's events to one. Kafka speaks its own protocol, so it is a
built-in driver rather than a package, and it runs on a native server.
Here the shop reads the warehouse's topic and publishes its own parcels
to another:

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

- **The connection.** `brokers:` lists the brokers the driver starts
  from, `host:port` separated by commas, the port 9092 when one gives
  none; it then reaches each partition's leader where the cluster says it
  is. `topic:` is the one topic the connection reads and publishes to,
  and `group:` the consumer group your app's servers read it as, which
  `receiving:` needs. Each is text or a `Text` setting; a topic or group
  is named as Kafka names a topic, 1 to 249 letters, digits, `.`, `_`
  and `-`. Problems are `connection.key_missing`,
  `connection.key_invalid` and `connection.value_invalid`, and the
  network report lists the brokers.
- **Signing in.** `credential:` signs in with SASL: `mechanism:`,
  `SaslMechanism.plain`, `scram_sha_256` or `scram_sha_512`;
  `username:`, text or a setting; and `password:`, a `secret: true`
  setting. SCRAM never sends the password, and checks that the broker
  holds it too. PLAIN sends it as it is, so it is refused toward a broker
  that is neither this machine nor reached over TLS. No password is ever
  logged or written into an error.
- **TLS.** A Kafka connection is secured as a database connection is
  ([PostgreSQL over TLS](05-data.md#postgresql-over-tls)): TLS checked
  against Mozilla's roots for the broker's name, but to this machine;
  `authority:`, a `Certificate` setting, for a cluster whose certificates
  a private authority signs, such as Aiven's; and `tls: false` for
  brokers on a private network that offer none, which the network report
  lists. A client certificate isn't taken: sign in with SASL.
- **Receiving.** Each server of your app is one member of the group,
  which hands each of the topic's partitions to one member with Kafka's
  own `range` assignor. A member starts each partition at the group's
  committed offset, or at the earliest offset Kafka keeps for a
  partition the group has never read. The tick reads ten messages at a
  time, as for any queue, and each poll heartbeats; an app that receives
  a topic ticks at least every 10 seconds, well inside the group's
  45-second session, and a member whose session lapses, its server
  stopped, has its partitions handed to the others. Each message is kept
  as a fetched one is ([How queues are received](#how-queues-are-received)),
  in its partition's order; its body is the record's value as UTF-8, and
  its key and headers aren't read.
- **Committed once kept.** The partition's offset is committed past each
  message once its event and id commit, as a repeat or once parked: the
  topic's equivalent of acknowledging it. A message the store can't take
  now stops its partition there; the offset stays before it, and the next
  tick reads it again with every message after it, while other
  partitions carry on. Messages are delivered at least once, and a
  repeat is dropped by its id. A rebalance between reading and committing
  hands the partition to another member, which reads the uncommitted
  messages again and drops them as repeats.
- **No dead-letter topic.** Kafka keeps a topic for its retention
  whether or not it is read, so nothing is retried on a timer: a message
  that can't be read as its event is parked whole in
  `jadpo_parked_messages`, as for every queue, and one the store can't
  take waits on the topic until it can. A position Kafka no longer keeps,
  its retention past it, starts again at the earliest offset it does.
- **What it reads.** Only what transactions committed: the records of an
  aborted transaction and the transaction markers are skipped. A batch in
  any codec Kafka names, gzip, Snappy, LZ4 or Zstandard, is read, so a
  producer's compression never stalls a partition.
- **Publishing.** Each event a delivery hands the connection is one
  record: keyed by the event's id, in the partition Kafka's own
  partitioner gives that key; its value the event's body as a webhook
  posts it, `{"id": "…", "type": "parcel.shipped", "data": {…}}`
  ([Publishing events outward](12-jobs-and-events.md#publishing-events-outward));
  and its headers `content-type` and the delivering work's
  `traceparent`. It is written uncompressed to the partition's leader and
  done once every replica in sync holds it. It is retried as a webhook's
  delivery is, under the same id: a broker that can't take it now, a
  topic or leader it can't find, or no answer, is tried again; a
  credential, certificate or rights refused fail it as `misconfigured`;
  any other refusal, such as a record too large, fails it as `refused`.
- **Natively only.** A Worker's isolate lives for one invocation, and a
  consumer stays a member of its group between reads, so a deployable
  built for Workers that reaches a Kafka connection is refused
  (`deployable.target_unsupported`; [Targets](#targets)): receive the
  topic in a native deployable, or bring it to a Cloudflare queue.
- **In development and tests.** `jadpo dev` reads no topic and logs each
  event it would publish, and a test's host catches each one, as for any
  publishing connection; neither needs the connection's settings. The
  driver's own tests run against an in-process Kafka double, and against
  a real broker when `JADPO_TEST_KAFKA_URL` names one.

A connection that `receiving:` reads gives `group:`
(`connection.key_missing`):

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

Use the WebSocket driver when your app holds a socket open to a device or
another server: to receive the events it sends as your own events, and to
send your app's events to it as they happen. A hub that reports each
button pressed, and takes commands to switch a light, is one connection.
It is a built-in driver, since a socket stays open between calls, and it
runs on a native server. Here the app reads a hub on the local network
and sends it commands:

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

`ButtonPressed` and `LightCommanded` are events of your app's, each with
its `wire_name:`, as for any queue ([Queues, through
`receiving`](12-jobs-and-events.md#queues-through-receiving)).

### The connection

- **`address:`** is the socket's `wss://` address, a `Url` setting or
  written out. `ws://`, with no TLS, is only for this machine, or for a
  private network with `tls: false` (below). It is listed in [the network
  report](#the-network-report) like any connection's host.
- **`private_network: true`** says the address is on a private network,
  such as a house's or an office's. Without it, Jadpo connects only to
  public addresses, as it does for a provider. With it, Jadpo connects
  only to private ones: IPv4's private ranges, its shared range (which
  Tailscale's addresses are in) and IPv6's unique local addresses. It
  never connects to a link-local address, where a cloud's metadata service
  answers, nor to a public one, so a name that changes can't send the
  socket elsewhere. This machine is reached either way. The network
  report says `private network` beside the host.
- **TLS** is checked as a database's is ([PostgreSQL over
  TLS](05-data.md#postgresql-over-tls)): against Mozilla's roots for the
  address's host, or against `authority:`, a `Certificate` setting, for a
  device that signs its own, such as a hub with a certificate of its own
  making. `tls: false` is for a device on a private network that offers
  none, and needs `private_network: true`. The report then says `without
  TLS`, so a reviewer sees that anything the socket carries, its
  credential included, crosses the network as it is.
- **`credential:`** is sent once, with the upgrade: `bearer:`, a `secret:
  true` setting sent as `Authorization: Bearer`, or `username:` and
  `password:`, sent as HTTP Basic. Neither is ever logged or written into
  an error. A device that wants its credential in a first message, or in
  its address, needs a package of its own.
- **`protocol:`** names the subprotocol to ask for, in
  `Sec-WebSocket-Protocol`, for a device that needs one. A device that
  doesn't agree to it fails the connection as `misconfigured`.

The driver's settings are checked as other connections' are
(`connection.key_missing`, `connection.key_invalid` and
`connection.value_invalid`). A connection without TLS off a private
network is one of them:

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

Each text frame the device sends is one message, read as a queue's
message is ([How queues are received](#how-queues-are-received)): its
`type_at:` field says which event it is, and its `id_at:` field is its id,
by which a repeat is dropped. `id_at:` may be left out for a device whose
messages carry no id; each message then takes a new id, and a repeat
can't be told apart.

- **In the order sent.** Messages are kept one at a time, in the order
  they came, each in a transaction with its id, and then delivered to
  your subscribers from the outbox.
- **What can't be read is parked.** A frame that isn't JSON, a type that
  isn't listed and a message that doesn't decode as its event are parked
  whole in `jadpo_parked_messages`, which `jadpo deliveries` lists,
  retries and dismisses, as for every queue. So is a binary frame.
- **When the store can't take it.** Jadpo stops reading the socket and
  tries again, so the device waits. A socket gives no receipt, so the
  device can't send again what Jadpo hadn't kept: messages are received
  at most once if the server stops before keeping them.
- **A frame over 64 KiB** closes the socket with 1009, and Jadpo
  reconnects.

### Publishing

Each event a delivery hands the connection is one text frame, the body a
webhook posts: `{"id": "…", "type": "light.commanded", "data": {…}}`
([Publishing events outward](12-jobs-and-events.md#publishing-events-outward)),
`traceparent` after `data` for an app you trust.

- **Written is sent.** The delivery ends once the frame is written to the
  socket. A socket gives no receipt, so a frame the connection lost after
  it was written isn't sent again.
- **While the socket is down,** each delivery waits, tried again as a
  webhook's is, under the same id.
- **`expires_after:`** says how long an event stays worth sending, from
  when it was emitted: a duration written out, at most 24 hours. A
  delivery not sent by then fails as `expired`, which `jadpo deliveries`
  shows. Every WebSocket publishing entry gives one, since a command a
  device gets an hour late, to open a door or start a heater, can do harm
  ([`publishing.invalid`](../errors/publishing.invalid.md)).
- **No order** is promised between events, as for every delivery, so an
  event carries what a device needs to tell old from new.
- **In a device's own spelling.** `events:` lists your app's own public
  events, written in Jadpo's spelling, and may also list a package's
  public event as `Package.Event`, as `receiving:` may, for a device whose
  names and values differ. Such an event names its `type` with a text
  `wire_name:` (`publishing.invalid` without one), and its `data` is
  written with the package's `wire_name:` and `wire:` spellings, as [the
  MQTT driver](#the-mqtt-driver)'s commands are.

### Staying connected

- **One server holds it.** Of a deployable's servers, exactly one holds
  each connection's socket at a time, chosen by a lock in the events
  store, so a device's messages aren't kept twice. When that server
  stops, another takes the socket within ten seconds.
- **Reconnecting.** A socket that closes, or can't be opened, is opened
  again after a wait that starts at one second and doubles to a minute,
  at a random point within each wait, so a hub that restarts isn't met by
  every app at once. Each closing and failed try is logged with the
  connection's name. `/health/ready` lists the connection under
  `integrations` as `connected` or `reconnecting`, and never fails for
  it, since a device that is off isn't the server's fault.
- **Keeping it alive.** Jadpo sends a WebSocket ping every 30 seconds, and
  reconnects when 90 seconds pass with nothing from the device, not even
  a pong.
- **A credential or certificate refused,** a 401, a 403 or a refused
  subprotocol, keeps reconnecting at the longest wait, since a device may
  be reset by hand, and logs each refusal as `misconfigured`.

### Where it runs

- **Natively only.** A Worker's isolate lives for one invocation and
  can't reach a private network, so a deployable built for Workers that
  reaches a WebSocket connection is refused
  (`deployable.target_unsupported`; [Targets](#targets)): hold the socket
  in a native deployable.
- **In development and tests.** `jadpo dev` opens no socket and logs each
  event it would publish, and a test's host catches each one, as for any
  publishing connection. A test of what a device sends emits the event,
  with its fixture's `wire_name:`, as a received message is kept. The
  driver's own tests run against an in-process WebSocket server.

## The MQTT driver
<!-- topic: the-mqtt-driver -->

Use the MQTT driver to receive what devices publish to an MQTT broker as
your app's events, and to publish your app's events to the topics they
read. Most devices in houses and buildings talk to a broker on the local
network, either themselves, as Tasmota's, ESPHome's and Shelly's firmware
do, or through a bridge such as Zigbee2MQTT. MQTT is a protocol of its own
that holds a session open, so this is a built-in driver, and it runs on a
native server. Here the app reads whether each plug is on, as Shelly's
plugs report it, and switches plugs:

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

A plug called `hall-lamp` publishes `on` to `shellies/hall-lamp/relay/0`,
which the app keeps as `PlugSwitched` with `device` set to `hall-lamp` and
`state` to `PlugState.on`. When an action emits `PlugCommanded` for
`hall-lamp` with `PlugState.off`, Jadpo publishes `off` to
`shellies/hall-lamp/relay/0/command`.

### The connection

- **`address:`** is the broker's `mqtts://` address, a `Url` setting or
  written out, port 8883 when it gives none. `mqtt://`, with no TLS and
  port 1883 by default, is only for this machine, or for a private network
  with `tls: false`. It is listed in [the network
  report](#the-network-report) like any connection's host.
- **`private_network: true`** says the broker is on a private network,
  such as a house's or an office's, as it does for [the WebSocket
  driver](#the-websocket-driver): Jadpo then connects only to private
  addresses, never to a link-local or a public one, and without it only to
  public ones. This machine is reached either way, and the network report
  says `private network` beside the host.
- **TLS** is checked as a database's is ([PostgreSQL over
  TLS](05-data.md#postgresql-over-tls)): against Mozilla's roots for the
  address's host, or against `authority:`, a `Certificate` setting, for a
  broker whose certificate you signed yourself. `tls: false` is for a
  broker on a private network that offers none, and needs
  `private_network: true`. The report then says `without TLS`, so a
  reviewer sees that the password and every message cross the network as
  they are. A client certificate isn't taken: sign in with a username and
  password.
- **`client_id:`** is the name the broker knows this deployment by, text
  or a `Text` setting: 1 to 64 letters, digits, `-` and `_`. A broker
  holds one session for each name and closes the older connection when a
  second one uses it, so give each deployment its own, such as one setting
  for staging and another for production. It is required, since a name
  Jadpo made up could be another client's.
- **`credential:`** gives `username:`, text or a setting, and `password:`,
  a `secret: true` setting, sent once as the connection opens. Neither is
  ever logged or written into an error. A broker that takes anyone leaves
  `credential:` out.
- **`version:`** pins the protocol, `MqttVersion.v5` or
  `MqttVersion.v3_1_1`. Without it, Jadpo speaks MQTT 5 and falls back to
  3.1.1 for a broker that answers it doesn't speak 5
  ([MQTT 5 and 3.1.1](#mqtt-5-and-311)).

The driver's settings are checked as other connections' are
(`connection.key_missing`, `connection.key_invalid` and
`connection.value_invalid`).

### Receiving

`topics:` maps each topic filter Jadpo subscribes to onto the events its
messages are. A filter is written as MQTT writes it: `/` between levels,
`+` for any one level, and `#`, as the last level, for any number of
levels, none included. A filter that starts with a wildcard never matches
a topic that starts with `$`, as MQTT says, so `$SYS/#` is written out to
read a broker's own reports.

- **A level as a field.** `{device}` matches one level, as `+` does, and
  puts that level in the event's `device` field. Every event the filter
  lists has the field, and none is named twice. Where the payload has a
  member of the same name, the topic's value is the one kept, since a
  broker's access rules are written for topics.
- **One event for each filter.** `events:` lists one event, and every
  message on the filter is that event, so most topics need nothing else.
  A filter whose messages are several kinds gives `type_at:`, the member
  holding the type, matched against each event's `wire_name:`, as for a
  queue ([Queues](#queues)). `id_at:` names the member holding a message's
  id, for a device that sends one; MQTT gives a message no id of its own,
  so Jadpo otherwise tells a repeat by how the broker sends it again
  ([Repeats](#repeats)).
- **A JSON object** is read as a queue's message is: the event from its
  root, every member the event doesn't declare left out.
- **One value: `payload_field:`.** Many devices publish a bare value, such
  as Tasmota's `ON`, Shelly's `on` or ESPHome's `21.5`. `payload_field:`
  names the event's field that the whole payload is. Every other field the
  event requires comes from the topic, and a filter with `payload_field:`
  gives no `type_at:` or `id_at:`.
- **How a bare value is read.** A payload read whole, and a level of the
  topic, is text. It is given as it is to a field the contract sends as
  text, such as a `Text`, an enum or a field with `wire: Wire.text`, and
  is read as JSON by any other: `21.5` as a number, `true` as a `Bool`.
  So `on` reads as `PlugState.on`, and `ON` needs an enum whose variant
  has `wire_name: "ON"`, in a device's package.
- **An empty payload** is MQTT's way of deleting a retained message
  ([Retained messages](#retained-messages)). It is no event: Jadpo
  acknowledges it and keeps nothing.
- **`qos:`**, 0, 1 or 2, is the most the broker is asked for, and 1 when
  left out: each message is received at least once while the session
  lasts ([Quality of service](#quality-of-service)). **`retained:
  false`** skips the message a broker keeps on a topic, which a new
  subscription is otherwise sent first, as each device's last state.

A device's package reads the device's numbers into the standard types with
[the built-in encodings](#the-built-in-encodings-wire), so neither the
package nor the app needs code of its own. Zigbee2MQTT publishes each
sensor's state to `zigbee2mqtt/<name>` as `{"temperature": 21.5,
"humidity": 48, "battery": 85, "linkquality": 120}`:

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

`hall` publishing `{"temperature": 21.5, "battery": 85}` is kept as
`ClimateReported` with `device` set to `hall`, a `Temperature` of 21.5 °C
and a `Percentage` of 85; `linkquality`, which the event doesn't declare,
is left out.

What can't be read is parked whole in `jadpo_parked_messages`, as for
every queue ([How queues are received](#how-queues-are-received)), and
acknowledged: a payload that isn't JSON where an object is expected, a type
that isn't listed, a value its event refuses, and a payload over 64 KiB.
`jadpo deliveries` lists, retries and dismisses each, by its connection and
topic.

These are each `receiving.invalid`, in `app.jadpo`: a filter with `#`
anywhere but alone in its last level, or with a wildcard or `{name}`
sharing a level with other characters; a `{name}` or `payload_field:` that
isn't a field of every event the filter lists; a filter with
`payload_field:` whose events require a field neither it nor the topic
gives; and two filters one topic could match, such as `tele/{device}/STATE`
and `tele/#`, so each message belongs to exactly one filter and a broker
never sends it twice. `$share/` isn't taken, since one server holds the
connection ([One server holds it](#one-server-holds-it)).

Two filters that could match one topic are one of them:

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

`topics:` maps each topic Jadpo publishes to onto the events sent there,
each event under one topic. A `{name}` level is filled from the event's
field of that name: its text, as the contract writes it, or its JSON for a
field the contract doesn't send as text. A topic has no wildcards, and a
value that is empty or holds `/`, `+` or `#` fails its delivery as
`refused`, since it would publish to another topic.

- **The payload** is the event's data as the contract writes it, a JSON
  object, the fields the topic gives left out. With `payload_field:` it is
  that one field alone, written as a bare value is read: its text, or its
  JSON. Every field of the event is then in the topic or the payload, so
  nothing an action set is quietly left out. On MQTT 5 the message also
  carries the event's id and type as the user properties `id` and `type`.
- **`qos:`**, 1 when left out, is how sure the broker's receipt is. At 1
  or 2 a delivery ends once the broker acknowledges the message; at 0 it
  ends once the message is written, and a message the connection lost then
  isn't sent again.
- **`retain: true`** has the broker keep the message as the topic's last,
  for clients that subscribe later. Use it for a topic that holds state,
  never for a command, which a device would carry out again each time it
  reconnects. It is `false` when left out.
- **`expires_after:`** says how long an event stays worth sending, from
  when it was emitted, at most 24 hours, as for [the WebSocket
  driver](#the-websocket-driver). A delivery not sent by then fails as
  `expired`. On MQTT 5 a message that isn't retained carries what is left
  of that time as its expiry, so a broker holding it for a device that is
  away drops it then. Every MQTT publishing entry gives one
  ([`publishing.invalid`](../errors/publishing.invalid.md)).
- **While the broker is away,** each delivery waits, tried again as a
  webhook's is, under the same id. A broker that refuses the message for
  this client, on MQTT 5, fails it as `misconfigured`, and one too large
  for the broker as `refused`.
- **No order** is promised between events, as for every delivery, so an
  event carries what a device needs to tell old from new.

These are each `publishing.invalid`: a topic with `+` or `#`, an event
under two topics, a `{name}` or `payload_field:` that isn't a field of
every event the topic lists, a field neither gives beside `payload_field:`,
and a topic that a receiving filter of the same connection matches, since
the app would receive its own events back.

### Publishing in a device's own spelling

Your app's own events are written in Jadpo's spelling: `PlugState.off`
is published as `off`, which Shelly's plugs read. A device that reads
another spelling, such as Tasmota's `ON` and `OFF`, takes commands
declared in a device's package, a public event whose enums and fields
carry `wire_name:` and `wire:` as a provider's do ([Spellings:
`wire_name:`](#spellings-wire_name)). `publishing:` lists it as
`Package.Event`, as `receiving:` does, and your action emits it:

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

Jadpo publishes `OFF` to `cmnd/hall-lamp/POWER`. A topic's levels and the
payload are written with the package's spellings, and the MQTT 5 `type`
property is the event's `wire_name:`, which such an event gives
(`publishing.invalid` without one). Only a device connection publishes a
package's event: everywhere else, what leaves is your app's own contract
([Publishing events outward](12-jobs-and-events.md#publishing-events-outward)).

### Where it runs

- **Natively only.** A Worker's isolate lives for one invocation, and a
  session stays open between messages, so a deployable built for Workers
  that reaches an MQTT connection is refused
  (`deployable.target_unsupported`; [Targets](#targets)): hold the
  connection in a native deployable.
- **In development and tests.** `jadpo dev` connects to no broker and logs
  each event it would publish, and a test's host catches each one, as for
  any publishing connection. A test of what a device sends emits the
  event, as a received message is kept. The driver's own tests run against
  an in-process broker that speaks both versions, and against a real one
  when `JADPO_TEST_MQTT_URL` names it.

How the session is kept, repeats told apart and a lost connection made
good is under [How the MQTT driver holds its
session](#how-the-mqtt-driver-holds-its-session).

## How the MQTT driver holds its session
<!-- topic: how-the-mqtt-driver-holds-its-session -->

This is the detail behind [The MQTT driver](#the-mqtt-driver): what each
quality of service promises, how a repeat is told apart, how long the
broker keeps the session, what retained messages do at startup, what
changes on MQTT 3.1.1, and how Jadpo stays connected.

### Quality of service

MQTT names three levels, and a message arrives at the lower of the level
its sender published at and the level the subscription asked for.

- **0, at most once.** The broker sends the message once and never again.
  Use it for readings sent every few seconds, where the next one makes up
  for a lost one.
- **1, at least once,** the default. Jadpo acknowledges a message only once
  the transaction keeping its event commits, so a message the server hadn't
  kept is sent again. Repeats are dropped, so each event is kept once.
- **2, exactly once at the broker.** It takes two more packets for each
  message, and Jadpo keeps each event once at level 1 already, so it is
  only worth asking for where a broker's rules need it.

### Repeats

A message at 1 or 2 that Jadpo kept, but stopped before acknowledging, is
sent again when it reconnects, with MQTT's mark for a repeat and the same
packet identifier, the number the broker gave it on this session.

- **With `id_at:`** the device's own id decides, kept under the
  connection's name in `jadpo_received_events` for 30 days, as for any
  queue.
- **Without it,** Jadpo records each message it keeps by its packet
  identifier and a digest of its topic and payload, in the same
  transaction as its event, until a message without the mark takes that
  identifier again. A marked message matching one recorded is acknowledged
  and dropped. A device that publishes the same reading twice sends two
  messages, and both are kept.
- **Lost with the session.** A broker forgets what it hadn't delivered
  when the session ends, so messages are received at least once while it
  lasts, an hour after the connection drops.

### The session

Jadpo connects with a session the broker keeps, so subscriptions and
messages sent at 1 or 2 wait for it while it is away.

- **For an hour.** On MQTT 5 Jadpo asks the broker to keep the session for
  an hour after the connection drops, long enough for a deploy or a
  restart. A broker that keeps it for less says so, and Jadpo logs it.
- **Subscribing.** When the broker has no session for it, Jadpo subscribes
  to every filter. When it has one, Jadpo subscribes only to filters a new
  build added, and unsubscribes from those it removed, so the session's
  subscriptions always match the build. The filters last subscribed are
  kept in the events store.
- **At most ten at a time.** Jadpo keeps one message at a time, and on
  MQTT 5 asks the broker to send at most ten it hasn't acknowledged, so a
  device that publishes in a burst waits at the broker.
- **In order.** Messages are kept in the order they came, each in its own
  transaction, and acknowledged in that order, as MQTT requires. They are
  then delivered to subscribers from the outbox, as any event is.
- **When the store can't take a message,** Jadpo closes the connection
  without acknowledging it, and reconnects after the wait below. The
  broker sends it again, with every message after it; one at 0 is lost,
  and the log counts it.
- **Size.** On MQTT 5 Jadpo tells the broker it takes packets up to 1 MiB,
  so a larger one isn't sent; on 3.1.1 it reads past one. Either is logged
  with its topic and size, and never kept.

### Retained messages

A broker keeps the last message published to a topic with the retain flag,
and sends it to each new subscription first. Devices and bridges retain
their state, so an app subscribing for the first time gets each device's
last state at once.

- **Once for each subscription.** A message is sent as retained only when
  the subscription is new, so a reconnect that finds its session doesn't
  bring them again. A session the broker forgot brings each again as the
  current state, kept as a new event, since what changed while Jadpo was
  away is lost with the session.
- **`retained: false`** asks the broker to send none for that filter.

### MQTT 5 and 3.1.1

Mosquitto, EMQX, HiveMQ and most other brokers speak both versions. Jadpo
speaks 5, and falls back to 3.1.1 for a broker that answers that it
doesn't speak 5, which it remembers for as long as the server runs, and
logs which version each connection speaks. On 3.1.1:

- **The session lasts** as long as the broker's own setting says.
- **Retained messages** are told by their flag, which a broker sets only
  on one it sends to a new subscription, so `retained: false` drops each as
  it comes.
- **Nothing expires at the broker.** `expires_after:` bounds when Jadpo
  sends, but a broker holding a message for a device that is away can
  hand it over later.
- **A refused message isn't reported.** A broker's acknowledgement carries
  no reason, so one its rules refuse is acknowledged and dropped, and no
  user properties go with a message.

### One server holds it

Of a deployable's servers, exactly one holds each connection's session at
a time, chosen by a lock in the events store, as for the WebSocket driver,
since a broker holds one session for each `client_id:`. That server
receives and publishes. When it stops, another takes the session within
ten seconds.

- **Reconnecting.** A connection that closes, or can't be opened, is opened
  again after a wait that starts at one second and doubles to a minute, at
  a random point within each wait, so a broker that restarts isn't met by
  every client at once. Each closing and failed try is logged with the
  connection's name. `/health/ready` lists the connection under
  `integrations` as `connected` or `reconnecting`, and never fails for it.
- **Keeping it alive.** Jadpo asks for a keep-alive of 30 seconds, or uses
  the one an MQTT 5 broker gives, pings when it has sent nothing for that
  long, and reconnects when 90 seconds pass with nothing from the broker.
- **Refused.** A username, password or `client_id:` the broker refuses
  keeps reconnecting at the longest wait, since a broker may be fixed by
  hand, and logs each refusal as `misconfigured`. So does a session taken
  over by another client using the same `client_id:`, so that two clients
  with one name don't keep closing each other's connections.

## Matter devices
<!-- topic: matter-devices -->

Use a Matter connection when your app controls lights, plug sockets,
sensors, thermostats and radiator valves itself: it switches a lamp from
an action, and hears a thermostat's temperature as one of your events. Matter is the standard
most smart-home devices speak, on Wi-Fi, on Ethernet or on Thread, a
low-power radio network ([Thread networks](#thread-networks)). Jadpo is
the controller, built in, so no hub, bridge or other program sits between
your app and the device. A device already set up in Apple Home or Google
Home joins your app as well, and stays in theirs.

The connection is one entry in `app.jadpo`, naming the setting that holds
the fabric's keys and the domains that may use it. Here an app keeps a
record of each lamp, switches it, and keeps whether it is on from what
the lamp reports:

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

`Driver.matter`, the `Matter.` types, the `home.on_off` calls and the
events are built into Jadpo. `Lamp`, `switch_lamp`, the subscriber and
`note_lamp_state` are your app's, and so are the failures, the query
`lamp_by_endpoint`, which finds the lamp an endpoint switches, and the
subscriber to `Matter.DeviceAdded` that makes a `Lamp` for each new
device that switches on and off ([What devices report](#what-devices-report)).
`home` is your name for the connection.

[Pairing Matter devices](#pairing-matter-devices) adds and removes
devices, [Controlling Matter devices](#controlling-matter-devices)
commands them and hears their reports, [Matter
types](19-standard-library.md#matter-types) lists the devices Jadpo knows
and the values they hold,
and [Thread networks](#thread-networks) reaches the devices on Thread.
[How the Matter controller works](#how-the-matter-controller-works) has
the detail.

### The connection

A Matter network that one controller runs is a **fabric**: the keys that
sign each device in, and the devices that trust them. Your app runs one
fabric, through one connection, beside the fabrics of any other app that
controls the same devices. An app has at most one Matter connection
(`connection.matter_repeated`).

- **`fabric:`** reads a `Matter.Fabric` setting, which holds the fabric's
  keys ([Making a fabric](#making-a-fabric)). It is always secret, as a
  `SigningKey` is, and your code can never read it.
- **`domains:`** lists the domains whose actions may call the connection,
  as for a provider (`connection.domain_not_listed`).
- **`label:`** is the name other apps show for your app among the
  device's controllers, such as "Connected services" in Apple Home: text
  of at most 32 characters, your application's name when you leave it
  out.
- **`interface:`** names the network interface Jadpo finds devices on,
  such as `eth0`, for a machine with several. Without it Jadpo uses every
  interface but loopback and those a container engine, a VPN or Jadpo
  itself made. A device is reached by the interface named alone, as it
  pairs and after: at an address on that interface's own networks, or at an
  IPv6 one, as a Thread device behind a border router has, that the
  machine's route leads to by that interface.
- **`test_devices: true`** lets devices with test certificates pair
  ([Test devices](#test-devices)).
- **`timeout:`**, **`rate_limit:`** and **`audit:`** change how commands
  are sent and kept ([Commands, reads and writes](#commands-reads-and-writes)).
- **`wifi:`** and **`thread:`** give what a device out of its box needs to
  join your network ([Pairing a new device](#pairing-a-new-device)), and
  `thread:` a Thread radio of Jadpo's own
  ([Thread networks](#thread-networks)).

Its settings are checked as other connections' are
(`connection.key_missing`, `connection.key_invalid` and
`connection.value_invalid`). [The network report](#the-network-report)
lists the connection as reaching `the local network`, for the domains
that call it, and `network.jadpo_record` keeps it as `host the local
network`, so a new Matter connection needs `NetworkChange.host_added`, as a
new connection does.

### Making a fabric

`jadpo matter fabric new` makes a fabric's keys on your machine, with no
network. Run it once for each place the app runs: your development
fabric, then production's.

```text
$ jadpo matter fabric new home_fabric --root-key ~/keys/home-fabric-root.pem
  fabric    5A3C9E01D2F4B687
  vendor    0xFFF1, a test vendor ID
  setting   HOME_FABRIC in .env.local
  root key  ~/keys/home-fabric-root.pem, readable by you only

✓ made  fabric home_fabric

→ jadpo matter pair  pairs its first device
```

- **The setting** holds what the running app needs: the fabric's id, the
  root certificate every device trusts, an intermediate key and
  certificate that sign each new device's certificate, Jadpo's own
  certificate and key on the fabric, and the fabric's group key. It is
  written to `.env.local` as `jadpo config set --generate` writes a key,
  and printed nowhere. `--stdout` writes it to its output instead, for a
  pipe into a secret manager, and refuses a terminal, as `jadpo config
  generate` does. A setting that already has a value is refused
  (`cli.config_generate_refused`), since replacing it leaves every device
  paired with it unreachable.
- **The root key** signs the intermediate key, and nothing else. It goes
  to the file `--root-key` names, which is made readable by you only and
  never overwritten, and the running app never holds it. Keep it offline:
  it is needed only to give the fabric a new intermediate key
  ([A new intermediate key](#a-new-intermediate-key)).
- **The vendor ID** is the one the CSA keeps for testing, `0xFFF1`, which
  other apps may show as an unknown vendor. `--vendor-id` gives one your
  company holds.

The devices on a fabric, and everything Jadpo knows of them, are kept in
the store `events: { store: }` names, so a backup of that database holds
them. Losing the setting means pairing every device again. Losing the
database, or restoring it from a copy made before a device joined, leaves
devices that still trust the fabric but that Jadpo no longer knows, which
are reset or removed in another app, then paired again.

In tests each run has a fabric of its own, as it has a value for every
secret, and no device is real ([In development and tests](#matter-in-development-and-tests)).

### Devices and endpoints

Jadpo keeps a record of each device on the fabric, a `Matter.Device`:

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

An **endpoint** is one part of a device: a power strip has one for each
socket, and a lamp with a sensor in it has one for the light and one for
the sensor. Each `Matter.DeviceEndpoint` gives its `endpoint`, a
`Matter.Endpoint`, its `device_types`, such as
`Matter.DeviceType.dimmable_light`, its `clusters`, the groups of
features it has, such as `Matter.Cluster.on_off`, and its `features`, the
optional features of each, such as `Matter.Thermostat.Feature.heating`.

A `Matter.Endpoint` is the address a command goes to: the device's `id`
and the endpoint's number. Your records keep one in a field, as `Lamp`
keeps `endpoint`, stored in two columns. Only Jadpo makes one: it is in a
`Matter.Device` and in every event a device sends. Your code can't build
one from its parts, and nothing read from outside holds one: a request, a
document `json.read` or a token's claims are read from, a model's answer
or a queue's message (`type.matter_endpoint_made`). No setting or
constant holds one, and a package can't name one. So nobody outside can
point a command at a device your records don't name. Your own records,
events and later runs hold endpoints as they hold any value.

An action reads the fabric's devices with `home.devices.get(device_id)`,
which fails `device_gone` for one no longer on it, and
`home.devices.list()`, a `Page<Matter.Device>` newest first. Neither
reaches the network. A `Matter.DeviceId` may come from a request, as when
a person picks a device to attach, since the action then reads the device
before it uses it.

### Keys and secrets

- **The fabric's keys** are in its setting, which only the connection
  reads ([Secrets](10-configuration-and-time.md#secrets)). The database
  holds no private key: only each device's certificate, which is public.
- **The root key** stays off the server.
- **Pairing codes and Wi-Fi and Thread credentials** are never stored,
  logged, put in an event or shown, and `jadpo dev`'s logs show them as
  `<redacted>`.
- **Who may command a device** is policy, and every command is logged
  ([Commands, reads and writes](#commands-reads-and-writes)).

### Where it runs

- **Natively only.** A Worker can't reach your house's network or keep a
  session with a device, so a deployable built for Workers that reaches a
  Matter connection is refused (`deployable.target_unsupported`;
  [Targets](#targets)).
- **One server holds the fabric.** Of an app's deployables, one reaches a
  Matter connection (`deployable.matter_shared`): serve the routes that
  command devices and run the subscribers that hear them in the same one.
  It runs as one server, held by a lock in the events store. A second
  server of it started against the same database waits as a standby: it
  answers `/health/ready` as not ready and serves nothing, and takes the
  fabric within ten seconds of the first stopping. The server holding it
  checks its lock every five seconds, and one whose check fails or isn't
  answered within five more stops commanding devices, since another may
  hold the fabric by then. The manifest lists the connection among what
  keeps a deployable on one server.
- **A controller that stops** by itself, or can't start, as when
  `interface:` names none the machine has, is logged with the reason and
  started again at the next check. Until it runs, a call to a device fails
  `unreachable`.
- **On the devices' network.** Jadpo finds devices by mDNS, on the local
  network, and reaches them over IPv6. In a container that needs the
  host's network, such as `network_mode: host`.
- **Linux and macOS.** Pairing over Bluetooth needs BlueZ running on
  Linux, and Apple's developer profile on a Mac
  ([Pairing a new device](#pairing-a-new-device)).
- **`/health/ready`** lists the connection under `integrations`, as
  `{"fabric": "held", "reachable": 2, "devices": 3}`: whether this server
  holds the fabric (`held`), waits for it (`standby`, and not ready) or
  runs `jadpo dev`'s stand-in (`no_fabric`), and how many devices are
  reachable of those on the fabric, with `"controller": "stopped"` while
  the controller isn't running, or `"failing"` while what carries its
  messages or finds its devices keeps failing and is tried again. A
  connection with a [Thread radio of its
  own](#through-a-radio-of-jadpos-own) adds how it is, `"radio":
  "joined"`: `opening`, `refused`, `joining`, `joined`, `lost` or
  `stopped`. It never fails for a device that is off, nor for the radio,
  and says nothing else of it, since anyone may read it.

### Matter in development and tests

- **In `jadpo dev`** the connection runs for real, with the fabric
  `.env.local` holds: a development fabric of its own, so a device paired
  in development is paired again in production, as a device holds several
  fabrics. With no fabric set it starts with an empty stand-in, so the app
  runs before you make one. `jadpo matter simulate on_off_plug_in_unit`
  adds a simulated device of any device type Jadpo knows to `jadpo dev`'s
  fabric, which answers as its clusters say, for working without
  hardware. It reports as a device does: its state as it joins, then what
  each command or write changes.
- **In tests** the connection is a simulated fabric with no devices.
  `make.Matter.Device { device_types: [Matter.DeviceType.dimmable_light] }`
  pairs one, as a data builder makes a record, with an endpoint for each
  device type holding the clusters it requires; `clusters:` and
  `features:` add optional ones, so a radiator valve is a `thermostat` and
  a `power_source` with `Matter.Thermostat.Feature.heating` and
  `Matter.PowerSource.Feature.battery`. Its calls answer through
  the connection's fake: a command answers done, and a read the state a
  simulated device of that type starts with, unless `fakes:` scripts a
  failure or a state, as for any connection's operation
  ([Fakes for integrations](13-testing.md#fakes-for-integrations)).
  `home.on_off.toggle.requests` lists what the code sent, each with its
  endpoint and fields, as a list of the command's type, such as
  `Matter.OnOff.Toggle`; a write or a read has none. Its devices report
  nothing by themselves: a test of a subscriber calls its action with the
  event the device would send, such as a `Matter.OnOff.Changed`.

A lamp switched through the plug it is plugged into, and its test:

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

A fake's script for a cluster call takes `unreachable`, `unsupported`,
`refused` and `device_gone`, and `lost` for an answer that never came;
a read's also takes a state, a `Matter.<Cluster>.State`. A simulated
device's endpoints are numbered from 1, one for each device type in
order; `clusters:` join the first, and each of `features:` every
endpoint with its cluster, or the first when none has it.

On `jadpo dev`, `jadpo matter simulate <device type>` adds a device with
no certificate to the development fabric, and `Matter.DeviceAdded` is
emitted for it as for a device paired. It keeps its clusters' attributes
in the running app, each from the specification's default: a write sets
its attribute, a read gives them all, and `on`, `off`, `toggle`,
`move_to_level` and `set_active_preset_request` change the attributes
they name; any other command answers done. A restart starts them afresh.
It needs a fabric `jadpo matter fabric new` made, as pairing does: the
empty stand-in has none to add it to.

Sharing a device isn't built yet ([What is built](#what-is-built)).

## Pairing Matter devices
<!-- topic: pairing-matter-devices -->

A device joins your app's fabric by pairing, from a code, and leaves it by
removal. Each device's certificates are checked before it joins
([Attestation](#attestation)).

And the lamp of [Matter devices](#matter-devices), told what its device
reports:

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

### Pairing a device

Pairing gives a device its certificate on your fabric. A device already
set up in another app is the usual start: in Apple Home, Google Home or
the maker's app, turn on the device's pairing mode, which shows a pairing
code, and give Jadpo that code within its window, usually 15 minutes. A
device on Ethernet, or one that has joined your Wi-Fi some other way,
pairs from the code on its label.

An operator pairs with `jadpo matter pair`, which asks for the code at a
hidden prompt:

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

Your app pairs from an action, so a person can add a device from your own
frontend:

```jadpo fragment
// domains/lighting/actions/add_device.jadpo
use app { home }

/// Starts pairing the device whose code a person typed.
action add_device(pairing: DevicePairing) -> Matter.PairingId {
    return home.devices.pair(pairing.code, label: pairing.label)
}
```

- **The code** is a `Matter.SetupCode`: the 11- or 21-digit code a device
  or an app shows, or the text of its QR code, which starts `MT:`. It is
  a [secret value](19-standard-library.md#secret-values), so it arrives
  in a request's body, as `DevicePairing`'s field does, and goes no
  further than the call: it is never stored, logged, put in an event or
  sent to a provider
  ([`type.setup_code_sent_to_provider`](../errors/type.setup_code_sent_to_provider.md)).
- **Who may pair.** The fabric's devices are none of your records, so an
  action that calls `home.devices` always needs a line under `actions:`,
  its own or that of an action that calls it
  ([The fabric's devices](09-policy.md#the-fabrics-devices)).
- **It takes a while.** Pairing can take a minute, so the call gives a
  `Matter.PairingId` straight away and pairs in the background. A
  `Matter.DeviceAdded` event carrying that id follows once the device has
  joined, or a `Matter.PairingFailed` saying why it didn't. An action that
  needs to finish the job keeps the id, in a record of its own, and its
  subscriber to `Matter.DeviceAdded` finds that record by it.
- **One at a time.** Pairings run in the order started, and at most 32
  wait: a pairing started past them fails as `interrupted`. So does one
  that the server's stopping interrupts, since the code was never kept to
  try again.
- **What Jadpo does.** It finds the device by the code's discriminator,
  opens a session with the code's passcode, verifies the device's
  attestation ([Attestation](#attestation)), issues its certificate,
  grants your fabric's administrator alone in the device's access list,
  sets `label:` as your app's name on the device, and reads its
  endpoints. Anything that fails before the last step leaves the device as
  it was, with no certificate of yours. [How the Matter controller
  works](#how-the-matter-controller-works) has each step.

`Matter.PairingFailed`'s `reason` is a `Matter.PairingRefusal`:

| Reason | Means |
|---|---|
| `not_found` | No device with the code's discriminator answered, on the network or, where it is searched, over Bluetooth |
| `wrong_code` | A device answered, and the passcode didn't open a session |
| `attestation` | It failed a check of [Attestation](#attestation): its certificates didn't verify against an authority Jadpo trusts, or its signature or its product's certification didn't |
| `test_device` | Its certificates are a test authority's, and the connection doesn't allow test devices |
| `revoked` | Its certificate is on the CSA's list of revoked ones |
| `no_network` | It needs Wi-Fi or Thread credentials the connection doesn't have |
| `refused` | The device refused a step, as its status said, was still busy pairing with someone else after a minute or more, or asked for a step Matter doesn't allow |
| `timed_out` | It stopped answering |
| `interrupted` | The server stopped while pairing, or lost the fabric or its store, or too many pairings were waiting |

The log says more of each, such as which check of its attestation failed,
as `jadpo matter pair` does.

### Pairing a new device

A device out of its box isn't on any network yet. Jadpo reaches it over
Bluetooth, from the code on its label, and hands it your network's
credentials before it pairs, as a phone does. The connection says which:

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

- **`wifi:`** gives the network's name, a `Text` setting, and its
  password, a `secret: true` setting, for a device that joins Wi-Fi. Make
  the name secret too if you'd rather it weren't seen.
- **`thread:`**, beside it, takes a `dataset:` that reads a
  `Matter.ThreadDataset` setting, the credentials of the Thread network a
  device joins ([Thread networks](#thread-networks)). It is always secret.

Give either or both: each device is given the one it joins. Both keys of
`wifi:` are required, and `dataset:` in `thread:`, and each reads a
setting, so none is in your code (`connection.key_missing`,
`connection.value_invalid`). A name longer than 32 bytes, a password that
isn't 8 to 64, or a dataset that isn't one stops the app as it starts,
naming the setting and never its value.

A device whose network the connection has no credentials for fails
`no_network`, before it is given a certificate, and `jadpo matter pair`
names joining that network as the step that failed. One on Ethernet needs
none.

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

A Thread device's screen says `Gave it the Thread network`. One that
joined, but that this machine has no route to, fails `timed_out`, naming
what the machine needs ([Through a border router on your
network](#through-a-border-router-on-your-network)).

The machine running the app needs Bluetooth, within a few metres of the
device:

- **On Linux**, through BlueZ, the system's Bluetooth service. Some
  systems let only the `bluetooth` group use it, so the user running the
  app must be in it there, and a container needs the host's
  `/run/dbus/system_bus_socket`. With `wifi:` or `thread:`, Jadpo turns on
  an adapter that is off.
- **On a Mac**, macOS keeps Matter's Bluetooth service for its own apps
  unless Apple's "Bluetooth Central Matter Client Developer Mode" profile
  is installed, which Apple offers to developers and which expires. The
  terminal must be allowed Bluetooth too, in System Settings under Privacy
  & Security. Without the profile, add the device to Apple Home and share
  it from there.

When Bluetooth can't be searched the network still is, and a pairing that
finds nothing says why in the log and in `jadpo matter pair`.

### Removing a device

`jadpo matter remove <device>`, or `home.devices.remove(device_id)` in an
action, takes a device off your fabric:

1. Jadpo tells the device to forget your fabric. Other apps that control
   it keep it.
2. It deletes the device's record, closes its session, and emits
   `Matter.DeviceRemoved` with `reason: Matter.RemovalReason.removed`, so
   your subscriber can delete or clear the records that held its
   endpoints.
3. From then on, a call to any of its endpoints fails `device_gone`.

A device that can't be reached keeps your certificate, so removing one is
refused (`matter.remove_unreachable`, or the call's `unreachable`) unless
you say to forget it: `--forget`, or `forget: true`. Jadpo then deletes
its record all the same, as `forgotten`, and says that the device still
holds your fabric until it is reset. A device's node id is never given to
another, even once the store is restored from an older copy, so a record
holding an old endpoint can't reach a new device.

A removal whose server or caller stops before the device answers is taken
up within a few minutes by the server holding the fabric: it is finished
when the device answers, and otherwise the device is back on the list, to
remove again.

A device can leave by itself, when it is reset or someone removes your app
from it in another app. Jadpo deletes its record, and emits
`Matter.DeviceRemoved` with `reason: Matter.RemovalReason.left`, when the
device says so over a session your fabric's keys opened: as it leaves, or
as it answers that it no longer holds your fabric.

A device reset where Jadpo can't hear it, as while the server is stopped,
can't open such a session afterwards. All it can do is say, unsigned, that
it doesn't know your fabric, which anything on the network could say in
its place. So that never removes a device: it counts as unreachable, a
call to it fails `unreachable`, and `jadpo matter devices` says that it
says it no longer holds your fabric. Remove it with `--forget`.

### Attestation

Every Matter device carries a certificate its maker's authority signed,
and the CSA, which keeps the Matter standard, certifies each product.
Jadpo checks both before a device joins your fabric, every time, so a
device that only claims to be a certified lock never gets a certificate
of yours. It checks:

- that the device's certificate chains through its maker's intermediate
  certificate to an authority the CSA lists, each certificate valid when
  it pairs and in the form Matter gives its place in the chain, and the
  vendor and product ids each carries agreeing;
- that neither certificate is on the CSA's list of revoked ones;
- that the device signed Jadpo's fresh challenge with that certificate's
  key, so the certificate is its own;
- that the CSA's certification of the product is signed by the CSA's
  keys, and names the vendor and product the device and its certificate
  name. A certification the CSA has given provisionally counts as any
  other, and such a device is `production`.

The authorities, the CSA's keys and the revocation list come with each
Jadpo release, from the CSA's ledger ([The trust
store](#the-trust-store)). A device that fails any check is refused,
whatever the connection says, and nothing turns a check off.

A maker's revocation list sometimes can't be read when a release is made.
A device that passes every check then pairs, though a list that may name
one of its certificates wasn't read, and the log warns of it once
(`matter.revocation_unknown`), with the device, each such list and why it
wasn't read. A device that a list Jadpo does have names is still refused.

A certificate can be revoked after its device has paired. So each time a
server takes the fabric, before it sends a command or listens to a device,
it checks every paired device against its own release's lists. One they
name is **revoked**, for every server and for good:

- the log says so once (`matter.device_revoked`), and `jadpo matter
  devices` shows it;
- commands, writes and reads fail `refused`, deliveries already waiting
  included, and it can't be shared;
- nothing it reports is kept or becomes an event;
- it stays on the fabric until you remove it, with `jadpo matter remove`
  or `home.devices.remove`.

A running app downloads no lists: it learns of a new revocation when you
deploy a newer release of Jadpo. While the lists can't be read, no server
takes the fabric. A device paired before Jadpo kept what a list names it by
isn't refused; `jadpo matter devices show` says its revocation is unknown.
A Thread network is yours rather than the app's, so being revoked changes
nothing of what a [border router](#jadpo-as-a-border-router) publishes or
passes on for a device.

#### Test devices

Devices made for testing, and devices you build yourself from Matter's
open-source code, carry certificates from the CSA's test authorities,
which anyone can sign with. Jadpo refuses them unless the connection says
`test_devices: true`. Their certificates are still checked in full, against
the test authorities, and each such device's `attestation` is
`Matter.Attestation.test`, which `jadpo matter devices` shows.

`test_devices: true` lets in devices nobody certified, so adding it needs
an [acceptance](18-records-and-manifest.md#acceptances),
`home: PolicyChange.matter_test_devices`, and the approval report lists
it.

### Sharing a device, and its access

`jadpo matter share <device>` opens a device's pairing window for 15
minutes and prints a pairing code, so another app can control it too:
the same multi-admin pairing another app gives Jadpo. A device's access
list holds an entry for each fabric, and Jadpo writes only its own, so
sharing a device, or pairing one another app shares, never changes what
another app may do. Removing it from either app leaves it in the other.

```text
$ jadpo matter share 4c1e77a0
  code     1398-710-2657
  qr code  MT:-24J0C0R15MZ5T5I300
  window   15 minutes, or until an app pairs with the code

✓ shared  Desk lamp · 4c1e77a0

→ jadpo matter share 4c1e77a0  makes a new code if this one is lost
```

- **The code is a new one each time**, made at random for that window,
  never the one on the device's label. It is shown once, to whoever ran
  the command: Jadpo keeps it nowhere and logs only that the device was
  shared. It works for one pairing, and the device closes the window by
  itself when that ends or the time is up.
- **Sharing a device again** while the window Jadpo opened is still open
  replaces it. The earlier code stops working, which the command says, and
  a pairing under way with it ends.
- **A window something else opened**, another app or the device's own
  button, is left open. The command says so and shows no code, since the
  device takes one window at a time.
- **A device that doesn't answer**, is being changed by another app or
  refuses isn't shared (`matter.unavailable`). If its answer is lost, its
  window may have opened with a code nobody has: it closes by itself, and
  sharing it again replaces it.

#### A new intermediate key

`jadpo matter fabric rotate home_fabric --root-key <file>` gives the
fabric a new intermediate key, signed by the root key, and Jadpo a new
certificate and key, writing the setting again as `fabric new` does. Every
device already paired keeps working, since it trusts the root, which stays.

No device is told anything, so none can be missed. A device accepts
Jadpo's old certificate and its new one alike, whether or not it was
switched on at the time. The setting is replaced whole or not at all, so a
rotation that is refused or stops half-way leaves one that works, and you
can run it again.

A running app read its setting as it started, so it uses the new keys once
it is started again. A deployable's servers can take the new setting one
at a time, and an app put back on the old setting still reaches its
devices.

A rotation doesn't shut out someone who has the old setting. Matter gives
a device no way to be told that an intermediate key is no longer good, so
whoever holds one can command every device on that fabric for as long as
the device trusts its root. If a fabric's setting leaks, take its devices
off it and pair them with a new fabric: remove each with `jadpo matter
remove`, delete the setting's line, make another with `jadpo matter fabric
new`, and pair them again.

## Controlling Matter devices
<!-- topic: controlling-matter-devices -->

Your actions command a device, read it and write its settings through the
connection, and what the device reports arrives as your events.

### Commands, reads and writes

Each cluster an endpoint has is a group of calls on the connection, named
in snake case: `home.on_off`, `home.level_control`, `home.thermostat`.
Each call takes the endpoint first:

| Call | Does | Example |
|---|---|---|
| `<cluster>.<command>(endpoint, ...)` | Sends one of the cluster's commands, its fields as named arguments | `home.level_control.move_to_level(lamp.endpoint, level: 128, transition_time: 1s)` |
| `<cluster>.write_<attribute>(endpoint, value)` | Sets one attribute the cluster lets you write | `home.thermostat.write_occupied_heating_setpoint(room.endpoint, 21degC)` |
| `<cluster>.read(endpoint)` | Reads the cluster's attributes from the device now | `home.thermostat.read(room.endpoint)`, a `Matter.Thermostat.State` |

The values are Jadpo's own types: a setpoint is a `Temperature`, a
transition a `Duration`, a mode an enum ([Matter
types](19-standard-library.md#matter-types)). A command field the device
may go without, such as `transition_time:`, may be left out. Only actions
call the connection, from the domains `domains:` lists, as for any
outside call, and never inside a loop (`effect.call_in_loop`): switching
every lamp off emits an event for each lamp, and a subscriber switches
each.

A call fails with Jadpo's Matter failures, mapped at the call as a
provider's are ([Failures](#failures)):

| Code | Kind | Means |
|---|---|---|
| `unreachable` | `unavailable` | No session could be opened, or the device didn't answer, and the command surely did nothing or is safe to send again |
| `unsupported` | `rejected` | The endpoint has no such cluster, command, attribute or feature. Jadpo checks its record of the device first, and sends nothing |
| `refused` | `rejected` | The device refused it; its `internal` field `status`, a `Matter.Status`, says why, such as `constraint_error` for a setpoint past its limits. Also a read the device answered with a value Matter doesn't allow, and any call to a [revoked](#attestation) device, which is sent nothing |
| `device_gone` | `not_found` | The device is no longer on the fabric |

Beside them the runtime raises `rate_limited`, `timed_out` and
`outcome_unknown`, as on any outside call.

#### Commands that are safe to send again

A command that sets a value, `on`, `off`, `move_to_level` or a write, does
the same thing however often it arrives. Jadpo's definitions mark each
such command as safe to repeat, so a call whose answer is lost is
`unreachable`, and is sent again as a call under a key is, and an action
may make several ([Several changing calls in one
action](12-jobs-and-events.md#several-changing-calls-in-one-action)).

A command that changes a value by a step, `toggle`, `step` or
`setpoint_raise_lower`, acts again each time it arrives. It is a changing
call with no key: the only changing call in its action
(`step.unkeyed`), and one whose answer is lost is `outcome_unknown`,
which parks a delivery for an operator rather than toggling twice
([Parked, never sent again blindly](16-built-in-services.md#parked-never-sent-again-blindly)).
So it is however the outcome was lost: the device's answer, the entry in
the log it was to be written to, the worker that sent it, or a run cut off
or started again after a concurrent change. Reads change nothing, and are
retried freely.

#### How long a call waits, and how often

- **`timeout:`** is how long a call waits for the device, 5 seconds by
  default and at most 30, its wait behind the calls made before it
  included. Matter sends each message again until the device
  acknowledges it, at the pace the device asks for, within that time. A
  call that hasn't been sent when its time ends never is, and fails
  `unreachable`, as does one made while 32 wait for the same device. A
  battery device that sleeps between reports may answer only when it
  wakes, so reading one can take the whole timeout.
- **`rate_limit:`** caps the commands and writes each device takes from
  your app: 10 each second by default, written `rate_limit: { commands:
  10 within: 1s }`. A call past it fails `rate_limited` and isn't sent.
  The cap guards a device, and a Thread network all its devices share,
  from code that sends in a burst, such as a slider sending every step.

#### Every command is kept

Jadpo keeps a log of every command and write sent through the
connection, as an [audit trail](16-built-in-services.md#audit-trail)
keeps a record's changes. Each entry has when it was sent; who sent it,
the caller, or `system` for a subscriber's or a schedule's command, with
the trace of the request that led to it; the action and request; the device and endpoint; the command or
attribute and its fields, as canonical text; and how it ended: `done`, the
device's status, `unreachable`, `rate_limited` or `outcome_unknown`.
Reads aren't kept, since they change nothing.

- **Written before it is sent.** The entry is written as `sending`
  before the command goes out, and its outcome once it is answered, so a
  command whose server stopped while it was out still has its entry. The
  server holding the fabric ends such an entry as `outcome_unknown` within
  two minutes, with its `Matter.CommandRecorded`.
- **`audit: { retention: { after: config.matter_log_retention } }`** says
  how long entries are kept, a `Duration` setting; a year when you leave
  it out.
- **Reading it.** `jadpo matter log` lists the entries, newest first, and
  `--device` one device's. When something subscribes to the built-in
  `Matter.CommandRecorded` event, or `publishing:` lists it, each entry is
  also emitted as that event, as `AuditEntryRecorded` is.
- **Erasure.** A person's erasure writes `<erased>` in place of their id
  in the entries they made, as it does in a history
  ([Erasure and the records it keeps](16-built-in-services.md#erasure-and-the-records-it-keeps)).

#### Who may send a command

A command to an endpoint read from one of your records counts, for
policy, as an update of that record: switching a lamp changes the lamp.
So the caller needs the record's `update` grant, or the action's line
under `actions:` names who may run it, as for an action's own writes
([Commands to a Matter device](09-policy.md#commands-to-a-matter-device)).

- **The gate follows the record the endpoint was read from.** Copying an
  endpoint into another record lets whoever may update that one command
  the device.
- **An endpoint read from no record** has no grant to decide it: one from
  `home.devices` or a device's event, one an action is given as a
  parameter, or one out of a list. The action that sends the command
  needs its own line under `actions:`, wherever it is called from.
- **A subscriber, a schedule or a later run** sends as the system, so the
  record's `update:`, or the action's line, names `Access.system`.
- **The check comes first**, before the device is looked up, so a caller
  who is refused learns nothing about the device.

### What devices report

`receiving:` lists the events your app takes from the connection. For
each cluster event it lists, such as `Matter.OnOff.Changed`, Jadpo
subscribes to that cluster on every endpoint of every device that has it,
and each change the device reports becomes the event, delivered to your
subscribers from the outbox at least once, as every event is.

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

Each cluster's event, `Matter.<Cluster>.Changed`, holds:

| Field | Type | Holds |
|---|---|---|
| `endpoint` | `Matter.Endpoint` | The endpoint that reported |
| `state` | `Matter.<Cluster>.State` | Every attribute of the cluster, as it now is |
| `changed` | `Set<Matter.<Cluster>.Attribute>` | Which of them this report changed |
| `received_at` | `Instant` | When Jadpo had the report |

- **Only changes.** Jadpo keeps each endpoint's last state, and the event
  with it, in one transaction. A report that changes nothing, such as the
  one a device sends again when its subscription is renewed, emits no
  event. What a device first reports, once it is paired or once
  `receiving:` lists the cluster, is a change from nothing: its event
  names every attribute the device has in `changed`.
- **Only what Matter allows.** A value the specification doesn't allow,
  such as a level past its range, is left out and logged, and the
  attribute stays as it was. So is a report from an endpoint or a cluster
  that isn't in the device's record.
- **`min_interval:` and `max_interval:`** ask how often a device reports:
  no sooner than the first after its last report, and at least once by
  the second, a report that only says it is there. They are 1 second and 1
  minute when you leave them out, and a minimum longer than that minute
  makes the maximum as long. Each is a duration written out, at most an
  hour, `max_interval:` no shorter than `min_interval:`
  ([`receiving.invalid`](../errors/receiving.invalid.md)). A device may
  choose a longer maximum, as a battery sensor does, and Jadpo follows
  what it chose, up to an hour. A device that reports sooner than the
  minimum is held to it: its reports until then become one event, with the
  latest value of each attribute.
- **No order** is promised between events, as for every delivery, so a
  subscriber that keeps a reading ignores one whose `received_at` is older
  than the one it has.

The device events need no cluster:

| Event | Fields | When |
|---|---|---|
| `Matter.DeviceAdded` | `device: Matter.Device`, `pairing: Matter.PairingId?` | A device joined the fabric; `pairing` is the id your action's pairing gave, and `none` for one `jadpo matter pair` paired |
| `Matter.PairingFailed` | `pairing: Matter.PairingId`, `reason: Matter.PairingRefusal` | A pairing your action started didn't finish |
| `Matter.DeviceChanged` | `device: Matter.Device` | A device's endpoints, names or software changed, as after an update |
| `Matter.DeviceRemoved` | `device_id: Matter.DeviceId`, `reason: Matter.RemovalReason` | A device left the fabric ([Removing a device](#removing-a-device)) |
| `Matter.ReachabilityChanged` | `device_id: Matter.DeviceId`, `reachable: Bool` | A device stopped answering, or answered again |

A device is unreachable once its `max_interval` passes with no report and
Jadpo's tries to reach it fail. Jadpo keeps trying, after a wait that
starts at one second and doubles to a minute, at a random point within
each, and when it answers again reads its state afresh, emitting a
`Changed` event for whatever changed meanwhile.

What a device reports is typed as your own data, so it goes straight into
a record. Here each temperature a sensor reports is kept as a
[time-series entity](05-data.md#time-series-entities-on-timescaledb)'s
reading, a `Temperature`:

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

A metering plug's draw is a `Power`, kept the same way, for a chart of
what a heater uses:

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

Its subscriber's action reads `report.state.active_power`, a `Power?`,
from each `Matter.ElectricalPowerMeasurement.Changed`, and a plug's
energy arrives the same way from `Matter.ElectricalEnergyMeasurement`, as
an `Energy`.

## Thread networks
<!-- topic: thread-networks -->

Thread is the low-power radio network many Matter devices use: sensors,
buttons, locks and radiator valves that run on batteries. A Thread network
reaches your other networks through a **border router**, a device that
sits on both. Jadpo reaches Thread devices in either of two ways, and both
can run at once. On its own network it can be [the border
router](#jadpo-as-a-border-router) too.

### Through a border router on your network

An Apple TV, a HomePod, a Google Nest hub and many other hubs are border
routers. Each publishes the Thread devices behind it on your network, and
routes to them, so Jadpo reaches them over IPv6 as it reaches a device on
Wi-Fi. A Thread device shared from another app pairs with nothing more
than its code.

The machine Jadpo runs on must take the routes the border router
announces. On Linux that is the interface's `accept_ra` at 1, or 2 when
the machine forwards packets, and `accept_ra_rt_info_max_plen` at 64.
When a device's only addresses are on a Thread network the machine has
no route to, Jadpo says so, naming those settings, in `jadpo matter
devices show` and in the log. A machine with two interfaces on that
network, such as Ethernet and Wi-Fi, may take the route on either, so
where `interface:` names one it must be the one the route leaves by.

To pair a Thread device out of its box, over Bluetooth, the connection
needs the network's credentials, its **dataset**, in `thread: { dataset:
}` ([Pairing a new device](#pairing-a-new-device)). There are two ways to
get it:

- **Paste it.** Many apps and border routers show the active dataset as
  hexadecimal text. `jadpo config set home_thread_dataset` asks for it at a
  hidden prompt, and keeps it exactly as it was pasted.
- **Fetch it from the border router.** A border router that shares its
  dataset shows a one-time code for a few minutes, when you ask for it in
  its own app. `jadpo thread dataset fetch home_thread_dataset` finds the
  border router on your network, asks for the code at a hidden prompt,
  reads the dataset over the secure session the code opens, and writes
  the setting. It tries the code once, since a border router stops taking
  a code after a few wrong ones. When the code is refused, or anything
  else goes wrong, nothing is written. A setting that has a value is left
  alone.

A dataset is checked when it is set and again as the app starts: at most
254 bytes, written as hexadecimal digits and nothing else, each part whole
and there once, with the network's key, channel, PAN ID, extended PAN ID,
name, mesh-local prefix and timestamp. What is wrong is named by its part,
never by its value. A part Jadpo doesn't know is kept, and given to a
device with the rest. A **pending** dataset, one the network hasn't
changed to yet, is refused: paste the active one.

The dataset is the network's as it was when it was copied. After its key
or channel changes, set it again, or new devices can't join; those already
on the network follow the change by themselves.

### Through a radio of Jadpo's own

A USB radio, a dongle, gives Jadpo a Thread radio of its own, so it is a
router on a Thread network rather than reaching one through another
device:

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

- **`radio:`** reads a `FilePath` setting naming the dongle's serial
  device. Use the name that stays put, `/dev/serial/by-id/...` on Linux,
  rather than `/dev/ttyACM0`, which can change when it is plugged in again.
  On a Mac it is `/dev/cu.usbmodem...` for a dongle with USB of its own,
  and `/dev/cu.usbserial-...` for one behind a serial chip, such as a
  CP210x. The app's user needs to read and
  write it, through the `dialout` group on most Linux systems. A radio
  needs the network it is on, so `radio:` without `dataset:` is
  `connection.key_missing`.
- **`dataset:`** names the network the radio is on. With the dataset of
  the network your border routers run, Jadpo joins it as another router,
  and reaches its devices both through its radio and through them. With a
  dataset of its own, made by `jadpo config set home_thread_dataset
  --generate`, Jadpo forms a new network, which only Jadpo reaches unless
  it is also a border router. A generated dataset has a random network
  key, ids, mesh-local prefix and commissioner key, a name of `jadpo-` and
  its PAN ID, and channel 15, 20 or 25, those between the channels most
  Wi-Fi uses.
- **One radio is one network,** and one program's: Jadpo holds the serial
  device while it uses it, so a second program is refused.

The server that holds the fabric runs the radio, and stops it when it
stops. The log says when Jadpo is on the network and as what
(`matter.radio_joined`, with the radio's firmware and Jadpo's role: a
`child` at first, then a `router`, or the `leader` that keeps the list of
routers), and when the radio is refused or lost (`matter.radio_refused`,
`matter.radio_lost`), and why. Neither stops the app: devices it reaches
over IP still answer, and Jadpo looks for the radio again, after a second
at first and at most every 30, and at once when it is plugged in. A radio
that resets or is plugged in again rejoins as the same router within a
minute, with no restart. What the network has told Jadpo is kept only
in memory, so a restarted app joins it again, from the dataset, as a new
one.

A Thread device out of its box pairs onto Jadpo's own network over
Bluetooth, as above, given that network's dataset. Jadpo then finds it
through the radio, and its address on the network, which the device
registers with Jadpo itself. Its messages go by the radio alone, so the
server needs no network interface for it.

A network has one place its devices register. On a network of its own that
is Jadpo. On one a hub's border router runs already, devices register
there, and Jadpo leaves them to: it finds them as the hub publishes them,
over IP, as [through a border
router](#through-a-border-router-on-your-network). Jadpo takes the place
within seconds of the network having no other. A restarted app hears from
the network's devices once they register afresh, which takes some tens of
seconds, and after a crash can take a few minutes where the network has
other routers.

#### Radios Jadpo works with

A radio running OpenThread's radio co-processor firmware, which speaks
Spinel over USB serial: Nordic's nRF52840 dongle, sticks built on
Silicon Labs' EFR32MG21 or MG24, and Espressif's ESP32-H2 or ESP32-C6,
each flashed with that firmware, at 460,800 baud or 115,200. As the app
starts, Jadpo checks that the serial device is there, that the app's user
can read and write it and that no other program has it, then asks the
radio for its firmware and protocol version. It refuses a radio on another
firmware, such as Zigbee's or a multiprotocol one, or on a version it
doesn't speak, naming what it found, and asks such a radio nothing more
until it is unplugged. Each refusal says what to do about it. A server
that waits as a standby checks its own device without opening it, and logs
what is wrong with it before it has to take over. `jadpo thread` shows the
radio, its firmware, the network, its channel, Jadpo's role on it and how
many devices it reaches ([`jadpo thread`](14-tooling.md#jadpo-thread)).

### Both at once

Jadpo reaches each device where it finds it: through its own radio for a
device on its own network, and over IP through a border router for the
rest. A device it finds both ways is reached through its radio, and over
IP when the radio can't reach it. Where Jadpo is itself the border router
that leads to a device, what it publishes of the device is no second way:
it leads back to the radio.

When the radio is lost, as when it is unplugged, the devices also found
over IP answer there from the next command on, and their reports follow
soon after. They go back to the radio once it has lasted 15 seconds,
or longer each time it is lost again within ten minutes, up to 15 minutes.
A command that was under way isn't sent again the other way: like any
whose answer is lost, it may have been done.

### Where Thread runs

A radio of Jadpo's own works on Linux and macOS. The border router needs
Linux. In a container the radio's serial device is passed in, and the
border router needs the host's network.

OpenThread, the Thread stack Jadpo runs on the radio, is built into a
deployable only when its connection names a radio, and building it needs
more than Rust ([What it compiles
with](14-tooling.md#what-it-compiles-with)). A released `jadpo` for Linux
or macOS has it, for `jadpo dev`.

## Jadpo as a border router
<!-- topic: jadpo-as-a-border-router -->

`border_router: true` in `thread:` makes Jadpo the border router for its
own network, so phones, other controllers and the rest of your network
reach its devices:

- it announces a route to the Thread network on your network, and an
  address range for your network when no router there gives it one;
- it publishes each Thread device on your network's mDNS, as the devices
  register themselves;
- it passes on what Matter needs between the two, and nothing else, and
  lets a Thread device reach a machine on your network that has no IPv6.

It goes beside the radio whose network it is:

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

It is written out as `true` or `false`, never read from a setting, and
without `radio:` it is `connection.key_missing`: Jadpo is the border
router of the network it is on itself.

A border router changes how your network routes, so adding
`border_router: true` needs an acceptance, `home:
NetworkChange.border_router`, and the network report lists it.

It needs Linux and two of its permissions, `CAP_NET_ADMIN` and
`CAP_NET_RAW`, which the deployable is given by its service manager, such
as systemd's `AmbientCapabilities=`, and a TUN device, `/dev/net/tun`.
`jadpo build` lists them on the deployable's `needs` line. A native
deployable runs on the system it is built on, so a build on a Mac or on
Windows is refused (`deployable.target_unsupported`). All this is of the
one deployable that reaches the connection ([Where it
runs](#where-it-runs-2)), which runs the radio: the app's others need
nothing. When no code the app runs reaches the connection, nothing would
route, so `border_router: true` is refused
([`connection.border_router_unused`](../errors/connection.border_router_unused.md)).

The deployable checks them as it starts, and stops naming each one it
lacks and how to give it:

| Lacking | Under systemd | In a container |
|---|---|---|
| `CAP_NET_ADMIN` or `CAP_NET_RAW` | `AmbientCapabilities=CAP_NET_ADMIN CAP_NET_RAW` | `--cap-add NET_ADMIN --cap-add NET_RAW`, its user root |
| A TUN device | `modprobe tun` | `--device /dev/net/tun` |
| Leave to open it | `DeviceAllow=/dev/net/tun rw` | `--device /dev/net/tun` |
| A netlink or a packet socket, in a unit that restricts them | `AF_NETLINK` and `AF_PACKET` in `RestrictAddressFamilies=` | Not restricted |
| IPv6, which Thread runs on | `sysctl net.ipv6.conf.default.disable_ipv6=0` | `--network host` |

Then it brings up a network interface of its own, `jadpo0` or the next
number free, and logs its name (`matter.border_router_opened`). The
interface lasts as long as the process: Linux removes it, with its
addresses and routes, when the app stops, and as surely when it crashes or
is killed. `jadpo dev`, which runs as you, is never a border router: it
uses the radio, brings up no interface and needs none of this.

### What it announces on your network

Once the radio is on its network, Jadpo gives the Thread network an address
range and announces two things on yours, as routers do (IPv6 router
advertisements):

- **A route** to the Thread network's range, of low preference: a machine
  that hears of the same range from another border router uses that one
  first.
- **An address range** for your own network, only when no router there gives
  it one, since a machine with no such address can't be answered. When a
  router starts to give one, Jadpo takes its own back. Of two border
  routers that each gave one, the lower stays, so every border router
  settles on the same.

It never announces itself as a way to the internet, so no machine sends its
other traffic to Jadpo. If your router has IPv6 turned off, the machines on
your network get addresses in Jadpo's range (`fd…`, which are private to
your home) and use them to reach Thread devices and each other. They reach
the internet over IPv4 as before. A hub that is a border router does the
same.

Everything announced lasts 30 minutes and is announced again every three.
When the app stops, Jadpo takes it back at once: the route goes, and
machines stop using the range for anything new. When it crashes or is
killed, it runs out by itself within 30 minutes. A radio that is lost
changes nothing for a minute, so one plugged in again isn't noticed.

Both ranges are worked out from the Thread network's extended PAN ID, so
they are the same after each restart, and nothing keeps them. That ID is no
secret: every border router publishes it.

**Which network.** The one on the interface that `interface:` names. With
none named it is the only network the machine is on, or of several the one
its default route goes by, leaving out those that container engines and
VPNs make. With several and no default route Jadpo announces nothing, and
says to name one. It stays on that network while it is there. When it goes
down, Jadpo waits ten seconds for it before it takes another, and when the
machine's address there changes, it announces again from the new one.

**What the machine needs.** Jadpo changes no setting of the machine's. It
listens for what other routers announce by itself, whatever `accept_ra` is.
Where your router gives the address range, the machine needs an address in
it. Jadpo knows by it which machines are on your network, and passes nothing
between them and the Thread network without one: `jadpo thread` and the log
(`matter.border_router_unreached`) say when it is missing. Linux takes one
with `accept_ra` at 1, or at 2 when the machine forwards packets, as some
container engines have it do. In a range of Jadpo's own, Jadpo gives it one.
Other Linux machines take the route when they are set to, as
[above](#through-a-border-router-on-your-network).

When another program on the machine, such as `radvd`, already makes it your
network's router, Jadpo announces nothing, since what it says would undo
what that program says. `jadpo thread` and the log then say to have that
program announce the route.

Beside other border routers on the same Thread network, as when Jadpo's
radio joined the network your hubs run, the network has one address range.
Where a hub gives it, Jadpo leaves both the range and the route to the hub.
Jadpo on two machines gives one Thread network the same range, and each
announces a route to it.

The log says what is announced and where
(`matter.border_router_announced`, with its `interface`, `route` and
`range`), and why it is nothing (`matter.border_router_unannounced`).
`jadpo thread` shows the same.

### Which devices it publishes

A Thread device tells its network's registration server where it is, for a
lease of an hour or two that it renews. That server is Jadpo, unless a hub
on the same Thread network already is. While it is, Jadpo publishes each
Matter device registered with it on your network by mDNS, where phones, hubs
and other controllers look for one. A change is published as it is
registered. A device that leaves, or whose lease ends, is taken back at once.

- **Only Matter's two services** are published: a device on a fabric
  (`_matter._tcp`), and one that can be paired, or shared with another app
  (`_matterc._udp`), with the text and the port it registered. Nothing else
  a device registers is.
- **Only under the names Matter makes**, which are digits, so no Thread
  device can pass for a printer or for the machine Jadpo runs on.
- **Only its addresses in the Thread network's own range**, the one the
  route goes to: none that works inside the Thread network alone, and never
  Jadpo's own there.
- **Only where that range is reached.** When another border router gives it,
  Jadpo has the range from the Thread network, where any device could say the
  same. So it publishes only while a router on your network announces a route
  to exactly that range, and only a private one (`fd…`) that isn't in use on
  your network. A hub may give the Thread network a range of the internet's
  that your router handed it. Jadpo can't tell that one from any other, so the
  devices registered with Jadpo aren't published then. `jadpo thread` and the
  log (`matter.border_router_unpublished`) say so after half a minute.
- **An address is the first device's to register it**, by the key a device
  registers with, until that lease ends, so no other device can say what is
  there. It has four names at most, and the 512 services Jadpo publishes are
  shared out, so a device with many leaves room for the rest.

A device that is reset has a new key, and normally a new address, so it
registers at once. One that comes back at its old address is refused until
its old lease ends, after an hour or two, 27 hours at most, and then
registers by itself. Until then it is neither published nor found through
Jadpo. Restarting the app forgets every registration, so the device is let
in the next time it tries.

Jadpo asks your network whether a name is free before it uses it, and leaves
a name that anything else answers to with whatever has it. When a device
goes over to another border router, such as a hub, Jadpo stops publishing it
as soon as that one asks for its name. It publishes the device again when
the device registers with Jadpo again, or once nothing else answers to the
name.

What is published lasts two minutes unless it is said again. When the app
stops, Jadpo takes it all back first. When it crashes or is killed, the
devices are gone from your network within two minutes. A radio that is lost
changes nothing for a minute.

It uses mDNS's port, UDP 5353, together with the machine's own mDNS, such as
Avahi or systemd-resolved, and takes nothing from it. A program that keeps
the port to itself leaves none: Jadpo then goes on as a border router
without publishing, says why in `jadpo thread` and the log
(`matter.border_router_unpublished`), and tries again every ten seconds.
`jadpo thread` shows how many devices are published, and how many another
machine answers for.

### What passes between the networks

Jadpo passes packets on itself, and never turns on Linux's own forwarding,
which would route every other network the machine is on too. So nothing
passes once the app has stopped, however it stopped, and it changes no rule or
setting. A stop takes back each address and route it made. After a crash or a
kill one may be left: where Jadpo gave your network its address range, this
machine keeps its address in it, and Linux's route to it, for up to 30
minutes.

Only this passes:

| From | To | What |
|---|---|---|
| A machine on your network | A Thread device | Matter (UDP, to port 5540 or one registered for that address), pings, and answers to what the device sent it |
| A Thread device | A machine on your network | UDP, but not to a network's own services, pings, and answers |

- **No registration opens another kind of port:** none below 1024, and not
  5683, 5684 or 61631, where devices take the Thread network's own commands.
- **Your network is the one it announces on,** by the address ranges the
  machine is in there, three at most. When routers give more, those it had
  first stay for as long as it has them. A machine with an address in the
  others alone doesn't reach the Thread devices, which `jadpo thread` and the
  log (`matter.border_router_unreached`) say. Nothing from or to the internet, a VPN, a container
  network or any other network of the machine's passes, and nor does a
  packet that claims an address it can't have.
- **A Thread device never reaches the machine Jadpo runs on through Jadpo,**
  at any of its addresses, so your database stays out of its reach. Linux
  tells Jadpo when the machine gains or loses an address, and nothing more
  passes until Jadpo has read them all again, or while it can't. Jadpo also
  asks Linux of each new host whether it is this machine. What a device says
  to Jadpo itself, as it registers or answers a command, comes over the
  radio.
- **Nor your network's own services,** at ports below 1024 and at 1900,
  5350, 5351 and 5353. Your router's could open your home to the internet:
  many open a port to whoever on your network asks (UPnP, NAT-PMP and PCP),
  and its name service (DNS) passes what it is asked on to others.
- **Not TCP, and nothing sent to a group.** Matter commands and reports are
  UDP. Another app's command to a group of devices at once doesn't reach
  Thread devices through Jadpo: it has to go to each.
- **No more than the radio carries,** half of it for any one address, and an
  eighth for pings, errors and what is sent to an address no device
  registered. So one busy machine leaves room for the rest. These limits
  aren't for a hostile one, which can send from as many made-up addresses as it
  likes: it can slow or stop what others send the devices for as long as it
  goes on, and gets nothing else by it.

OpenThread's own border router, which many hubs run, lets your whole network
reach every port of a Thread device. Jadpo doesn't: a device may trust
whatever reaches it over Thread, and no Matter app needs more. A machine that
is refused is told so (ICMPv6), ten times a second at most.

What comes in from your network goes past the machine's own firewall, since
Jadpo takes it before the firewall does, and the rules above hold instead.
What Jadpo sends on your network goes through the firewall's `OUTPUT` rules.
On a machine that forwards IPv6 already, a firewall that *rejects* rather
than drops what it won't forward tells your network's machines that a Thread
device can't be reached, though Jadpo passed the packet on. Have it drop
what is for the range `jadpo thread` shows as `route`.

Another program on the same machine as Jadpo, such as a second Matter
controller, finds the devices and doesn't reach them. Run it on another
machine, or share the device with it through a hub.

**A machine with no IPv6** is reached by a Thread device at an address made
from its IPv4 one (NAT64), in a range Jadpo tells the Thread network of while
its machine has an IPv4 address on your network. Only machines on that same
network are reached, never the internet, for UDP and pings, and only when the
device writes first. To the machine it reaches, Jadpo's own is the sender, as
with any NAT: one that trusts Jadpo's machine by its address trusts every
Thread device over UDP. A device has 8 such exchanges at once, all of them 64,
and one ends two minutes after the device last sent anything in it, or sooner
when a new one needs its place: the device's own oldest, or of all 64 the
oldest of the device that has most. Where another border router offers the Thread network such a range, Jadpo leaves it
to that one.

**When a device is found and doesn't answer,** `jadpo thread` says how far
its packets get:

| `jadpo thread` shows | Then |
|---|---|
| `passed  0 to devices` | The other machine has no way to the Thread network. On it, `ip -6 route` should list the range shown as `route`. A phone or hub takes it by itself, and Linux [when it is set to](#through-a-border-router-on-your-network) |
| `refused` with `to or from elsewhere` | It is on another network than Jadpo, such as a guest one |
| `refused` with `not Matter's` | It asks for something that isn't Matter |
| Packets to devices and none from them | The device doesn't answer: `jadpo matter devices` says whether it answers Jadpo |

### What its permissions reach

One thread of the server's has them, the border router's. The others have
neither: not those that answer requests, not the one that reads the radio,
and not the programs the server starts. A service manager gives a server that
isn't root its permissions in a way that all of those would have them too, so
Jadpo gives them up as it starts, before anything else, in every thread but
that one.

A server that is root in a container gives them up in the same way. The
programs it starts there are root too, and Linux would give them both back
but for a limit that Jadpo sets while it has `CAP_SETPCAP`, as it has in
Docker unless you drop that. Leave it there: without it those programs have
both.

## How the Matter controller works
<!-- topic: how-the-matter-controller-works -->

This is the detail behind [Matter devices](#matter-devices): the steps of
a pairing, what is kept and where, and how sessions and subscriptions are
held. A reader adding a device doesn't need it.

### Pairing, step by step

1. **Finding the device.** Jadpo browses `_matterc._udp` on mDNS for a
   device advertising the code's discriminator, and scans Bluetooth for it
   at the same time: with `wifi:` or `thread:`, and without them on Linux
   when an adapter is on, so that a device needing a network fails
   `no_network`. Devices on the network are tried first, one device at a
   time, and up to 16 with that discriminator. One that another code
   opens, or that doesn't answer within 30 seconds, is passed over, and
   the search goes on 12 seconds more for the one meant, on the network
   and over Bluetooth. If it finds none, the pairing fails for the last
   one's reason. One that is busy, as a device is for up to a minute after
   someone else's pairing with it went quiet, is asked again up to seven
   times, 2 seconds later at first and 15 at most, while the search for
   others goes on; one that ends the session for another reason before the
   passcode was tried is asked twice more. All of this ends two minutes
   after the pairing began, but for a try under way.
2. **Opening a session.** The code's passcode opens a PASE session, the
   password-based one Matter uses only for pairing. The device says how
   many rounds of key derivation the passcode takes, which Jadpo does only
   from 1,000 to 100,000, the range Matter allows. The pairing fails
   `wrong_code` only once the device has answered with what its own
   passcode makes and that differs: a device that refuses before then has
   said nothing of the code.
3. **Arming the fail-safe.** Jadpo asks the device to undo everything the
   pairing does unless it finishes within 60 seconds.
4. **Attestation.** Jadpo reads the device's certificate chain and its
   product's certification, sends a random nonce, and checks the chain,
   the revocation list, the device's signature over its answer and the
   session's challenge, and the certification, in that order
   ([Attestation](#attestation), [The trust store](#the-trust-store)).
5. **Its certificate.** The device makes a key pair and sends a request
   for a certificate; Jadpo checks the request, issues the certificate
   with the intermediate key, a node id and no end date, since many
   devices have no clock, and the device installs it beside the fabric's
   root certificate and group key. The node id is the one after the last
   given, or the time in milliseconds since 1970 when that is more, so
   none is given twice even once the store is restored from an older copy.
6. **Its access list.** Jadpo writes its own fabric's entry, administer
   for Jadpo's node and nothing else. Entries are kept by fabric, so no
   other app's entry is read or changed.
7. **Its endpoints.** Over the PASE session still, Jadpo reads the
   device's basic information, its vendor, product, serial number and
   software version, and each endpoint's device types, clusters and
   features, and checks the record they make against `Matter.Device`.
8. **Its network.** A device found over Bluetooth is given the credentials
   of the network it needs, Wi-Fi's or Thread's, over the PASE session,
   and joins. The fail-safe is armed again for as long as the device says
   joining takes, from 20 seconds to 60, and the 60 every pairing has. Many
   devices drop Bluetooth as they join, so this is the last thing asked
   over it, and an answer lost there ends nothing: the next step says
   whether it joined.
9. **Its operational session.** Jadpo finds the device as
   `<compressed fabric id>-<node id>` under `_matter._tcp`, on mDNS or
   among the devices registered on its own Thread network, opens a CASE
   session with the device's new certificate, and sends
   `CommissioningComplete`, which ends the fail-safe. A device that has
   just joined is looked for until its fail-safe is about to pass. It then
   sets the connection's `label:` as your fabric's label on the device.
10. **Its record.** Jadpo commits the device's record and certificate and
    deletes the pairing's own record in one transaction, with
    `Matter.DeviceAdded`.

The device's record is written as `pairing` as the pairing starts, with
its node id, so a server that stops between steps never leaves a device
holding a certificate Jadpo doesn't know. The server that holds the
fabric next waits until the pairing's fail-safe has passed, so the
device has undone it, then deletes the record and fails the pairing
`interrupted`. A pairing stopped once `CommissioningComplete` was sent
may have left the device holding the certificate, so its record is kept
as `removing` and the device is told to forget your fabric, as a
removal does. The code is never written, so nothing is tried again.

### What is kept

In the store `events: { store: }` names, beside the outbox:

| Table | Holds |
|---|---|
| `jadpo_matter_devices` | Each device's record, its certificate, its state, `pairing`, `paired` or `removing`, whether it is reachable, and the issuer and serial number of the two certificates its attestation was checked by, and when it was found revoked |
| `jadpo_matter_state` | Each subscribed endpoint's last state, by cluster, with the device's data version |
| `jadpo_matter_log` | The command log |
| `jadpo_matter_pairings` | Each pairing under way, never its code |
| `jadpo_matter_fabric` | The fabric's id and the next node id, which only grows |

Each change to them is one transaction with the events it emits. A
removal is written as `removing` before Jadpo tells the device, and
deleted once the device answers, or forgotten. One still `removing` two
minutes later has lost whoever asked for it, so the server holding the
fabric tells the device again, and puts it back as `paired` when it
doesn't answer.

### Sessions and messages

- **One session for each device**, a CASE session opened with Jadpo's
  certificate and resumed after a short break without the full handshake.
  Jadpo follows a device's address by mDNS, so a device that moves to
  another address is found again.
- **A device on Jadpo's own Thread network** registers its address and
  services with Jadpo (RFC 9665), signed with a key of its own, which holds
  its names from then on: no other key can register them until a week or so
  after it was last heard, unless room is short and the name has had nothing
  registered the longest. While pairing, mDNS is given eight tenths of a
  second to find a device first. An address is kept only while it is on
  the Thread network and not on a network of one of the server's own
  interfaces. A registration says only where to look: the session proves
  who the device is, as over any network. Jadpo keeps at most 256 devices'
  registrations, each of 32 services and 8 addresses on that network, for
  the time asked, between 30 seconds and 27 hours.
- **A device registered there and found by mDNS too** has its session
  opened through the radio, and over IP as well when that fails or takes
  more than a second and a half; the first to open is the one used. One
  only IP reached is tried there first for a minute, doubling to an hour
  each time it happens again. When a device changes its way, the new
  session opens before the old one closes, its subscription is opened again
  on the new one, and a request stays on the session it was sent on. While
  Jadpo has a radio, a session that left a command without an answer isn't
  used for the next, which opens another.
- **Messages** go over UDP, the machine's own or, for a device on that
  network, OpenThread's by the radio, each sent again until the device
  acknowledges it, at the intervals the device advertises, with a random
  spread.
- **Commands to one device** go in the order the calls were made, and
  those to at most 16 devices at once.
- **One device holds up no other**, nor the app: each device's reports,
  calls and removal run apart, and the subscribers of its events run in
  tasks of their own.
- **What a device may send is bounded.** An answer or a report is at most
  1,024 messages and 65,536 values, its lists nested 16 deep, and a report
  takes at most a minute. Of each cluster 256 attributes are kept, and of
  each device 64 endpoints. An answer past them counts as lost, and a
  report past them ends the subscription, which is opened again. Text a
  device gives is kept without control characters or those that change the
  direction of text.

### Subscriptions

- **One subscription for each device**, covering every cluster
  `receiving:` lists on every endpoint, with the device's descriptor and
  basic information, so a change to its endpoints or software is heard
  too.
- **Its first report** holds the whole state, which Jadpo compares with
  what it kept.
- **An event's id** in the outbox is made from the device, the endpoint,
  the cluster and the version the device gives the cluster's data. Where
  a device counts its versions afresh, so that the outbox holds the id
  already, the change is kept under a new one.
- **A subscription that lapses** is opened again, with a new session when
  the old one is gone. Until it is, the device counts as unreachable once
  its `max_interval` has passed. A longest time without a report past an
  hour, the most Matter lets a device choose, counts as an hour.
- **Reachability** is kept with the device's record, so a server started
  again says nothing of a device that still answers.
- **Up to 64 devices** hold their sessions at once. Past that the session
  idle longest is closed for another's, and opened again.

### The trust store

Each release carries the store [Attestation](#attestation) checks
against, in two halves kept apart:

- **Production**: every authority the CSA's ledger, its Distributed
  Compliance Ledger, approves for device attestation, the keys the CSA's
  certification authority issued for signing certifications, and every
  certificate revoked under them, from the revocation list each maker
  publishes at the address the ledger names.
- **Test**: the CSA's published development and test authorities, its
  test certification key, and the certificates their published lists
  revoke. A device whose chain ends at a test authority, whose
  certification is signed with the test key, or whose certification is
  for development and test, is a test device, let in only with
  `test_devices: true` ([Test devices](#test-devices)).

The production half is read from the ledger as a step of making a
release, never while a device pairs, so pairing doesn't depend on the
CSA's service. Before it is written, everything read is checked again:
each authority signed itself, each certification key was signed by the
CSA's certification authority, and each revocation list was signed by
its maker's key, which chains to an authority the ledger approves. A list
that can't be read, fails a check or was to be replaced by now is named in
the store with the reason and the key id of the issuer it is for. The
entries of a list that was only due to be replaced still count, and
Jadpo warns of no device for it; a device that one of the others may name
pairs with a warning ([Attestation](#attestation)). A certificate revoked
once stays revoked, whatever a later list leaves out. The release
is refused while the store is more than 30 days old, so a release's
lists and its makers are never older than that.

The checks run in order, and the first that fails refuses the device:

1. **The chain**: each certificate in the form Matter gives its place,
   each issued by the next by name, key id and signature, ending at an
   authority in the store, a production one before a test one; each
   valid at the time of pairing, the authority's included; their vendor
   and product ids agreeing.
2. **Revocation**: neither the device's certificate nor its
   intermediate on the store's lists, which fails `revoked`. A list the
   store names as not read refuses nothing: it is for a device when its
   issuer's key id is the one either certificate names, or, where the
   store has no key id for it, when its vendor is the device's.
3. **The challenge**: the device's key signed its answer followed by
   the session's own attestation challenge, and the answer carries the
   random nonce Jadpo sent.
4. **The certification**: signed by a key in the store, and naming the
   vendor and product the device's basic information and certificates
   name, and its authority when it lists the ones it allows.
5. **A test device**: refused `test_device` unless the connection says
   `test_devices: true`, once every check above has passed.

Every other failure is `attestation`. The log and `jadpo matter pair` name
the check that failed, such as `the intermediate certificate has expired`.

## How queues are received
<!-- topic: how-queues-are-received -->

This is the detail behind [Queues](#queues): when a message is
acknowledged, what is parked, how messages are read and fetched, and how
a package provides `receiving`, and `publishing`, the outward twin. The
Cloudflare Queues driver is under
[The Cloudflare Queues driver](#the-cloudflare-queues-driver), and the
Kafka driver under [The Kafka driver](#the-kafka-driver).

- **When a message is acknowledged.** Once the transaction keeping its
  event commits: in one read-committed transaction in the events' store,
  its id is recorded under `queue <connection>` in `jadpo_received_events`
  and its outbox row and a delivery for each subscriber are written, as a
  webhook's are; then the message is deleted from the queue. Its
  subscribers run from the outbox with their usual retries, and one that
  gives up is parked as any delivery is, so "after the subscriber's
  transaction commits" is read as the transaction that hands the event to
  them; tying the message to each subscriber's run would keep a second
  retry budget beside the outbox's. A repeat, its id recorded already, is
  deleted and keeps nothing. Ids are deleted by the tick after 30 days, as
  a webhook's are.
- **Parked, never dropped.** A message whose type the queue doesn't list
  (`unlisted_type`), one that can't be read as its event (`unreadable`:
  not JSON, no id or type where the queue says, a field its event refuses,
  each problem kept by field and rule, never a value) and one over 64 KB as
  its event (`too_large`) are kept whole in `jadpo_parked_messages`, once
  per queue and body, and deleted from the queue. `jadpo deliveries` lists
  each as `failed` (`queue warehouse_queue · OrderShipped`, its reason as
  the code); `retry` makes it `pending` and the app's next tick reads it
  again with the build running then, keeping it or parking it again;
  `dismiss` sets it aside, deleted by the tick 30 days later. A message the
  store can't take now is left on the queue, which sends it again, and the
  queue's own dead-letter queue takes one that keeps failing, which on
  Cloudflare Queues the Worker parks; one whose event the store refuses
  as a statement, as it would every time, is parked `unreadable`.
- **Reading a message.** Its body is JSON; its id is the text or whole
  number at `id_at:`, its type the text at `type_at:`, matched against
  each listed event's `wire_name:`; a queue of one kind has no type. The
  event is read from the body's root, every member it doesn't declare left
  out, the queue's own id and type among them, as a webhook's are.
- **Naming the events.** `events:` names each event as code does: the
  app's own imported on a `use` line in `app.jadpo` (`use stock/events {
  OrderShipped }`), or a package's public one as `Package.Event`. With
  `type_at:` each gives a text `wire_name:`, no two alike; without it the
  queue lists one event. Anything else is `receiving.invalid`, and with no
  store to keep the events in, `event.store_required`.
- **When it is received.** On the tick: each queue is asked for up to ten
  messages at a time, again while a batch comes back full, at most ten
  times a tick, within the tick's budget; up to 20 parked messages an
  operator retried are read first. An app that receives a queue ticks at
  least every 10 seconds. On Workers the queue's consumer is handed
  batches instead ("The Cloudflare Queues driver").
- **How a package provides it.** `provides/receiving.jadpo` holds
  `provide receiving` with `receive:` (`call:`, `input:`, `messages:
  response.<field>`, `body: item.<field>`, `handle: item.<field>`) and
  `acknowledge:` (`call:`, `input:` with `message.handle`). Each input is
  keyed by the operation's input field and given `settings.<name>`, a
  setting the package declares, or text, a whole number or a flag; every
  required field is mapped, the list is a list of objects, and the body and
  the handle are text. An operation whose answer the package's own
  `decode:` reads can't be mapped. Problems are `package.provider_invalid`
  in the mapping's file. An installed package's resources a mapping
  calls are loaded with it.
- **AWS's JSON protocol.** `Protocol.aws_json` sends every call as a
  `POST` with `Content-Type: application/x-amz-json-1.0`, its body the
  input (`{}` without one), naming the operation in `X-Amz-Target:
  <target>.<Operation>`, its name in UpperCamelCase
  (`receive_message` is `ReceiveMessage`). A refusal's code at
  `error_code:` is AWS's error type, read after its `#` in
  lower_snake_case (`com.amazonaws.sqs#QueueDoesNotExist` is
  `queue_does_not_exist`). The provider key `aws: { service: target: }`
  names the service requests are signed for and the operations'
  prefix; `aws_json` needs `target:` and `aws_sigv4` needs `service:`
  (`package.provider_invalid`).
- **AWS Signature Version 4.** `CredentialScheme.aws_sigv4` signs every
  header but `user-agent`, with `Host` and `X-Amz-Date`, over the body's
  SHA-256, as AWS's published test suite and worked example sign, which
  its tests check. The connection gives `credential: { key_id:
  config.<name>  secret: config.<name> }`, the secret a secret setting
  (`connection.value_invalid` otherwise). The region is read from an AWS
  host, `<service>.<region>.amazonaws.com`, and is `us-east-1` for any
  other, as AWS's own tools sign for a local emulator; host placeholders
  wait for a package with fixed regional hosts, so the SQS package's
  connection gives its endpoint with `host:`. The secret appears in no
  header, problem or log line.
- **A member a provider leaves out.** On a provider's wire, a field its
  type may hold `none` in reads as `none` when the provider leaves its
  member out, as SQS leaves `Messages` out of an empty receive; the app's
  own contract still needs the member.
- **How a package provides `publishing`.** `provides/publishing.jadpo`
  maps the one operation, `publish:`, onto one of the package's, its
  `input:` keyed by the
  operation's input field names. A field is given a part of the event:
  `event.message`, the JSON a queue is sent
  ([Publishing events outward](12-jobs-and-events.md#publishing-events-outward)),
  to a text field as text or to a `Bytes` field as its bytes; `event.id`
  or `event.type` to a text field. Or it is given `settings.<name>`, a
  value written there, or a nested block: an object's fields, or the
  fields of the one item of a list of objects, since each delivery
  publishes one event. `event.message` is sent somewhere, and every
  required field is mapped (`package.provider_invalid` otherwise). SQS's
  maps `SendMessage`:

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

  Pub/Sub's `publish` takes a list of messages, each one's `data` in
  Base64, so its mapping gives `messages: { data: event.message }`, and
  Cloudflare Queues' HTTP API takes `body: event.message` with
  `content_type: "text"`, a consumer reading the text as JSON.
- **The SQS package**, `AmazonSqs.v2012_11_05`, is installed with
  `jadpo package add`. It maps `ReceiveMessage` and `DeleteMessage`, and
  marks `ReceiveMessage` safe to send again, since repeating it only hides
  other messages for a while; and for `publishing`, `SendMessage`, each
  event's message its `MessageBody`. Its tests run against a local fake
  of SQS's JSON API that checks each signature.

> Capability mappings other than `receiving`'s, `email`'s, `search`'s,
> `publishing`'s and `ai`'s aren't built yet: one is `toolchain.not_built_yet`.

## Webhook replies, handshakes and further signature schemes
<!-- topic: webhook-replies-handshakes-and-further-signature-schemes -->

This is the detail behind [Webhooks that need a reply](#webhooks-that-need-a-reply)
and [Handshakes](#handshakes): how the Twilio, Slack and SNS signatures
are checked, how each handshake is answered, and how a reply is made,
kept and limited.

- **Twilio.** `SignatureScheme.twilio`: `X-Twilio-Signature`, the Base64
  of the HMAC-SHA1 under the auth token (the connection's secret) of the
  URL Twilio requested followed by each form member's name and value,
  sorted by name and, for a name sent twice, by value. The URL is
  `https://`, the request's `Host` and its path and query, tried with
  `:443` written and without, as Twilio's own libraries do; Twilio sends
  only to HTTPS and a proxy in front of the host ends the TLS. It signs no
  time, so no age is checked; a repeat is dropped by its id. The body is
  a form (`400 invalid_request` otherwise), read as JSON of its members'
  text, a name sent twice a list, so the places and fields name form
  members (`event_id: "CallSid"`).
- **Slack.** `SignatureScheme.slack`, since no other scheme checks
  Slack's events: `X-Slack-Signature: v0=<hex>`, the HMAC-SHA-256 of
  `v0:<X-Slack-Request-Timestamp>:<body>` under the signing secret, with
  the five-minute tolerance.
- **SNS.** `SignatureScheme.sns`: the message's own `Signature`, RSA
  PKCS #1 v1.5 over the members SNS lists for its `Type`, with SHA-1
  (`SignatureVersion` 1) or SHA-256 (2), by the RSA key (2,048 bits or
  more) of the certificate at its `SigningCertURL`, valid at the host's
  time; the chain isn't checked, since the certificate comes over HTTPS
  from AWS's own host. Any AWS account can have SNS sign a message from
  its own topic, so the connection's `secret:` is the topic's ARN, and a
  message from any other topic is refused before anything is fetched.
  The certificate is fetched only from `https://sns.<region>.amazonaws.com`
  (or `.amazonaws.com.cn`), a `.pem` path with no port, credentials or
  query, by the host's guard for the runtime's own requests: HTTPS only,
  no redirect followed, connected only to the public address it checked
  (never loopback, private, link-local, shared, reserved or multicast,
  and an IPv4 address carried inside IPv6, by NAT64, 6to4 or Teredo,
  judged as itself),
  at most 16 KB within five seconds; each certificate is kept for a day.
  SNS signs the time it published and its retries keep it, so the
  five-minute tolerance holds only ahead of the host's clock: a message
  signed 30 days ago or more, as long as a received id is kept, is
  refused, so any replay within that is a repeat by its `MessageId`. A
  certificate that can't be fetched is `503 unavailable`, so SNS sends it
  again; a host that reaches nothing answers so.
  The `Message`, when it holds JSON, is read as that JSON, so places reach
  inside it (`"Message.type"`). Anything but a `Notification` carries no
  event: answered `204`.
- **Handshakes.** `handshake:` names `WebhookHandshake.sns`, `.slack` or
  `.microsoft_graph` (`package.provider_invalid` otherwise); SNS's and
  Slack's need `SignatureScheme.sns` and `.slack`, which sign them
  (`package.provider_invalid` otherwise). SNS's `SubscriptionConfirmation`,
  signed and from the topic, is confirmed by a `GET` of its `SubscribeURL`
  on an SNS host through the same guard (`204` when SNS took it, `503`
  otherwise). Slack's `url_verification`, once signed, is answered
  `200` with `{"challenge": ...}`. Microsoft Graph's validation is the
  only request answered before a signature is looked for, since Graph
  signs none: a `POST` whose query gives one `validationToken` of at most
  1,024 characters, none a control character, answered `200` with the
  token as `text/plain; charset=utf-8` and `X-Content-Type-Options:
  nosniff` (`400 invalid_request` for one that isn't).
- **Replies.** `reply:` in a webhook event a package declares names an
  `Object` of the package's own (`package.wire_invalid` otherwise); on
  any other event `reply` is reserved (`type.reserved_field_name`), so it
  is never a field. The connection's `replies:` keys each event needing a
  reply by its name in lower_snake_case, `incoming_call:`, naming an
  action `<domain>.<action>` (any domain; the app's `use` line for it, as
  `on_first_sign_in:`'s) that takes the one event and returns the reply
  type: a key no such event has is `connection.key_invalid`, a value that
  isn't such an action `connection.value_invalid`, and an event needing a
  reply with none `connection.key_missing`. Subscribing to such an event
  is `subscriber.event_invalid`: it isn't kept in the outbox.
- **Answering.** After the signature and the body are read, the event's
  id is claimed in `jadpo_received_events` (its new `reply` column empty)
  in a statement of its own; the action runs as the system, reaching no
  tenant's records, in its own transaction, as
  `on_first_sign_in:`'s does; its reply is encoded with
  the reply type's codec on the provider's wire and sent `200` as
  `application/json`, and kept over the claim once the action has
  committed. A repeat that finds the reply is answered with it, one that
  finds a claim younger than a minute `409 conflict` ("The webhook is
  still being answered."), and a claim older than that, left by a process
  that stopped, is taken over. A failure gives the claim back, so the
  provider's retry runs the action again: a declared failure answered as
  a route answers it, `unavailable` `503`, a fault `500`. Keeping the
  reply follows the action's commit rather than joining it, since the
  action may write another store: if that statement fails, a retry after
  the claim lapses runs the action again.
- **What a reply may show.** What the reply action reaches whose list
  doesn't name `Access.system` is `policy.system_grant_missing` at its
  `replies:` entry.
  The reply goes back to whoever sent the webhook, so each field it
  carries, or that decided it, is one anyone at all may read
  (`policy.output_field_unproved`), a record the action created holding
  what it set. Whether records are there reaches the sender too: a reply
  counting or testing for records only the system may read, or a failure
  decided by it, is refused the same way, and the action's failure,
  answered to the sender as its reply is, is held to the same proof, what
  decides it and its client fields
  ([Field restrictions](09-policy.md#field-restrictions)).

- **Replies in XML.** `reply_format:` in `webhooks:` names
  `ReplyFormat.json`, what a reply is when it is left out, or
  `ReplyFormat.xml` (`package.provider_invalid` otherwise). With `xml`,
  each reply is written by its type's codec as XML rather than JSON, its
  built-in encodings and spellings the same, and sent `200` as
  `text/xml`: `<?xml version="1.0" encoding="UTF-8"?>` and the root
  element, with no whitespace, document type, entity, comment or
  processing instruction. The root is named by the reply type's own
  `wire_name:`, which no other object type gives
  (`package.wire_name_invalid`), or by its name. Each spelling that
  names an element or attribute is an XML name: a letter or `_`, then
  letters, digits, `_`, `-` and `.`, no `:`, not starting with `xml` in
  any case (`package.wire_name_invalid`). A field is an attribute when
  it holds one value written as one JSON string, number or boolean, the
  element's text when it says `wire: Wire.xml_text`, a child element
  when it holds an object or an enum any of whose variants carries
  fields, and a list or set of child elements; a map, a list of lists,
  a standard type written as several members (`Money`), `decode:` and
  `encode:`, `wire_parts:`, a second text field and a text field beside
  child elements are `package.wire_invalid` at the field, and so is
  `Wire.xml_text` in a type no reply written as XML reaches. Text is
  escaped `&amp;`, `&lt;` and `&gt;`, a carriage return `&#13;`;
  an attribute, in double quotes, also `&quot;`, `&#9;` and `&#10;`. A
  value holding a character XML 1.0 can't carry, a control character
  but a tab, a line feed or a carriage return, or U+FFFE or U+FFFF, is a
  fault: the claim is given back and the provider answered `500`, never a
  reply with the character dropped. A repeat is answered with the kept
  reply as `text/xml`. Nothing in Jadpo reads XML: Twilio sends its
  webhooks as forms.

> Graph's own notification check, its `clientState` in the body, isn't a
> signature scheme yet.


## Package actions and recipes
<!-- topic: package-actions-and-recipes -->

This is the detail behind a package's actions, in
[What package code may do](#what-package-code-may-do), and its
[Recipes](#recipes): what a package action may call, how the app calls
one, and how `jadpo package recipe` copies a recipe into your app.

- **Calling its own API.** In a package's action, `<resource>.<operation>(input)`
  calls one of its package's operations, public or not, by its bare names;
  a function or a test of the package calling one is
  `effect.function_persistence`. The operation's failures are the
  package's own, so they pass on to the action's `fails` with `attempt`
  as a library function's do, or are handled with `match`. At run time
  the call goes through the connection the app called the action
  through, with its credential, host, timeout and fake.
- **No other action.** A package's action calling another action, its
  package's or any other, is `package.action_invalid`. A package action
  calls only its own package's operations and pure functions.
- **No setting and no sign-in.** A `config.<name>` read anywhere in a
  package's code but its tests, a key given to a `crypto` call's `key:`
  included, is `package.action_invalid`: a package reads none of the
  app's settings, so it can neither send one to its API nor sign or
  decrypt with the app's keys; what its provider needs reaches it
  through the connection's `credential:`. So is a call of `sessions.*`,
  `magic_links.*` or `test_passkeys.*` in a package's code: who is
  signed in is the app's own.
- **The app's call.** `connection.<action>(...)` calls a `public` action
  of the connection's package, from an action of a domain its
  `domains:` lists (`connection.domain_not_listed` otherwise), with the
  action's parameters as written; one without `public` is
  `package.not_public`. Its package failures are mapped at the call by
  their codes, as an operation's are (`failure.attempt_required` when
  nothing maps them), and one no arm maps is a fault; its `attempt` may
  not map `timed_out:`, since its calls are several, or may be. An
  unknown name through the connection lists its public operations and
  actions.
- **Steps.** A package action's changing calls count as the calling
  action's on its longest way through, and the keys the runtime derives
  carry on the caller's step numbering, so a second package action, or
  the app's own call after one, continues it. A package action over 8 is
  `step.too_many` where it is declared, which `jadpo package check`'s
  `compiles` row shows, so it can't be published.
- **Emitting.** `emit` in a `public` package action is
  `package.action_invalid`; one without `public`, which only the
  package's subscribers run, emits the package's own events ("Package
  subscribers and recipes in `sample/`").
- **A resource and an action of one name** is `package.action_invalid`
  at the action.
- **The surface.** Each `public` action is an entry after the
  operations, `action <name>` with its file, its `signature` and a `fails`
  line per failure, compared between versions as a function's is.
- **Fakes.** A test's `fakes:` may script any of the package's
  operations, public or not, when the package has actions, since those
  reach the ones it keeps to itself; a package action runs its real code
  in a test, as every package's code does. The provider plan holds every
  operation of a connection's package.
- **`jadpo package recipe <package> <recipe> --into <domain>`** finds the
  package as `jadpo package show` does and copies every file under its
  `recipes/<recipe>/`, hidden ones left out, to the same path under
  `domains/<domain>/`, which must be one of the app's domains. It copies
  all or nothing: a file the domain already has is never written over,
  and naming one refuses the copy with `cli.package_arguments`. The files
  are copied as they are; `jadpo check` then shows what to fit to the app.
  The screen lists each file written, the footer counts them, and the
  hint is `jadpo check`, designed with the CLI design language:

```text
Copied recipe track_parcels into domains/shipping
    domains/shipping/actions/track_parcel.jadpo
    domains/shipping/schedules/track_nightly.jadpo

recipe copied: Couriers.v1, track_parcels, 2 files

next: jadpo check  shows what to fit to the app
```

## Package subscribers and recipes in `sample/`
<!-- topic: package-subscribers-and-recipes-in-sample -->

What a package's own subscribers hear and emit, and how
`jadpo package check` compiles a package's recipes in its `sample/` app.

- **What a package's subscriber hears.** A subscriber in a package's
  `subscribers/` listens with `on:` for an event its webhooks bring: one
  of the package's events with `wire_name:`, its provider declaring
  `webhooks:`, public or not. Any other event, the package's own events
  among them, is `subscriber.event_invalid`, so what a package makes of a
  webhook is for the app's subscribers. Its `run:` calls one of the
  package's own actions with the event or its fields
  (`subscriber.run_invalid` otherwise); `retry:` is as any subscriber's.
- **Through the connection it came in on.** A package's subscriber hears
  each connection that gives its package `webhooks: { secret: }`, and
  only the events that came in on that connection: one delivery each,
  named `subscriber <Package>.<name> <connection>` (`subscriber
  AcmePay.renewal payments`), so a package connected twice runs its
  subscriber once per webhook, through the connection the webhook named.
  Its action's operations go through that connection, with its
  credential, host, timeout and fake; its changing calls are the
  delivery's steps, keyed by the delivery, as a subscriber's action's
  are; and a delivery is held while that connection's circuit breaker is
  open.
- **What a package's action emits.** An action without `public`, which
  only the package's subscribers run, emits the package's own events. An
  event a package's action emits and that gives no `wire_name:` is the
  package's own, and needs neither `wire_name:` nor `occurred_at`;
  `wire_name:` marks an event the provider sends, and emitting one is
  `package.action_invalid`, since only a signed webhook brings it. An
  event with neither `wire_name:` nor an action emitting it is still
  `package.wire_name_invalid` in a package that receives webhooks. What
  it emits is kept where the package's webhooks are, `events: { store:
  }` or the only store of the app's records, and reaches the app's
  subscribers of its public events; a package's subscriber never hears
  it, and one without `public` reaches no one.
- **Recipes in `sample/`.** `jadpo package check` compiles each recipe on
  its own, copied into the one domain of the package's `sample/` app
  (its `app.jadpo` and `domains/`), with the package placed as the
  sample's own integration, as the bar places it for its own compile, so a
  recipe names the package as an app's own integration does; the
  migrations and records a recipe would need aren't asked for, since an
  app writes its own once it copies the recipe. The `recipes` row reads
  `1 recipe compiles in sample/`, or which didn't; a recipe's problem is
  shown at `recipes/<recipe>/<file>` and a problem of the sample's own at
  `sample/<file>`, once. A package with recipes and no `sample/app.jadpo`,
  or a sample with no domain or several, is `publish.sample_missing`.
  The row isn't shown for a package with no recipes, and waits when the
  package has errors.
- **A recipe's own tests** (its `.test.jadpo` files) run in the scratch
  app it compiled in, each file as `jadpo test <file>` runs one, once the
  recipe compiles, so they test the recipe as an app that copies it
  has it; the generated tests and the sample's own aren't run. A recipe
  that needs tables has its first migration written there first, as
  `jadpo migrate new <recipe>` writes one. The row then reads `1 recipe,
  2 tests pass`, or `1 of 2 recipe tests failed` with each failed test's
  report at `recipes/<recipe>/<file>` and its `rerun` `jadpo package
  check`; `--json` gives it whole, `1 recipe compiles in sample/, 2 tests
  pass`. With no test database the row waits, saying so, and a run
  refused before it starts is shown as its problems.

## How polls and `max_concurrent:` run
<!-- topic: how-polls-and-max-concurrent-run -->

This is the detail behind [Polls](#polls) and a connection's
`max_concurrent:`: what a poll declares, when it runs and what it keeps,
and how the cap on calls at once is counted.

- **A poll's keys.** Each entry of `polls:` in `provider.jadpo` is a
  block of `call:`, `every:` and `emits:`, each required and nothing
  else (`package.provider_invalid`). `call:` names one of the package's
  operations, public or not, that takes no `input:` and isn't `changes:
  true`, since a poll reads a feed that doesn't depend on the app's data
  (checking each of the app's records is the app's schedule calling the
  package), and whose `output:` is an `Object` read by the package's
  types, with no `decode:` of its own, as a queue's mapping is. `every:`
  is a duration of a minute or more: the tick runs once a minute.
- **What it emits.** `emits:` names an `Event` of the package that is
  `public`, since only the app's subscribers hear it, and gives no
  `wire_name:`, which marks one the provider sends; it is the package's
  own, as one its action emits is, so a package that receives webhooks
  needs no `wire_name:` or `occurred_at` on it. Each of its fields is a
  field of the answer of the same name and type, and only those count
  when the runtime asks whether the answer changed: a time the answer was
  fetched, left out of the event, never does. An event of fields the
  answer hasn't is refused at `emits:`.
- **The connection's interval.** `polls: { <name>: <interval> }` on a
  connection gives one of its package's polls another interval, a
  duration of a minute or more; a name the package's `polls:` hasn't is
  `connection.key_invalid` with the nearest, a shorter or unwritten
  interval `connection.value_invalid`, and `polls:` on a connection to a
  package with none `connection.key_invalid`.
- **Only while subscribed.** A poll runs for each connection to its
  package while one of the app's subscribers listens for its event, and
  is left out of the plan otherwise, so nothing is called and no state
  kept. Its events are kept where the package's webhooks would be, in
  `events: { store: }` or the only store of the app's records
  (`event.store_required` at the connection otherwise), with
  `jadpo_polls`, by `poll <connection>.<poll>`: when it is next due, the
  digest of the event it last kept and when that changed.
- **Running it.** On each tick, after the queues, one statement takes a
  poll that is due, or has never run, and moves it on by its interval, so
  of several instances only one calls it; one due later than a whole new
  interval away, since shortened, is due at once. The row keeps the
  interval it was last claimed under, `jadpo_polls.every_ms`, so only a
  poll claimed under another interval than the connection's now counts
  as shortened, and a second tick at the same moment, or an instance
  whose clock is behind, never calls the provider again within the
  interval. The column may be `NULL`, since a migration adds it to a
  table that may hold rows, and a row without it counts once as claimed
  under another interval. The operation is called
  as the runtime's own work, through the connection, with no request and
  no function of the package's, logged and retried as any call is. The
  event is made from the answer's fields, written with its codec and
  read back, and the SHA-256 of what is written compared with the last
  digest: the same keeps nothing; a change, or the first answer, keeps
  the event with a delivery for each subscriber and the digest in one
  transaction, the digest checked again there. A failed call keeps
  nothing, is reported by the tick under the poll's name, and is due
  again a minute later. A poll's first answer is emitted, so the app
  learns the current prices without waiting for them to change.
- **`max_concurrent:`** in `provider.jadpo` is a whole number of at
  least 1 (`package.provider_invalid`), and a connection's may only lower
  it (`connection.value_invalid` past it); a connection may give one when
  its package gives none. The cap is per app instance: the process's,
  shared by its worker threads, or an isolate's on Workers, and a test's
  host keeps its own. A provider call takes one of its connection's slots
  for each attempt and gives it back once answered, so none is held while
  a retry waits; a further call waits for one, a route's within its
  deadline. A subscriber's delivery calling out through a connection
  whose slots are all out is given back as claimed, its attempt not
  counted, due again a second later for the next sweep; its wait counts
  towards `within:`, as a release after a shutdown does. Polls' calls
  wait as any call does.
- **On Workers** the cap is counted per isolate: Workers runs many
  isolates, and a cap across them would need a Durable Object and a round
  trip per call. So the deploy report and `jadpo check` say "on Workers,
  per instance" (`jadpo check`'s "On Workers" lists each capped
  connection a deployable built for Workers reaches, and `jadpo build`'s
  `calls` line each Worker's); a provider that needs a hard global limit
  enforces it on its side, and its rate-limit answers already make calls
  back off.
- **Between an isolate's invocations** a slot one invocation gives back
  is handed to the call of another that has waited longest, which finds
  it on its own timer every 10 ms rather than being woken by the first,
  since Workers runs each invocation's work in its own context. A call
  holding a slot says so every second, and one not heard from for five
  seconds is forgotten, as is a waiter that stopped looking, so an
  invocation Workers ended mid-call never keeps a slot. Natively the
  process's waiters are woken by the call that gives a slot back.
- **The surface.** A poll's event is one of the package's public types
  and in its surface as any is; the polls themselves and
  `max_concurrent:` join the provider's entry once the surface tells an
  addition inside an entry from a breaking change, since any change to
  the provider's entry counts as breaking.

## Enum values and failures through a package
<!-- topic: enum-values-and-failures-through-a-package -->

How your app writes a package's enum values and failures: through the
package's name, as its types are.

- **One path for every name through a package.** An enum's value is
  written through its package as its type is, `AcmeCouriers.Window.morning`,
  and through the package and its version while two are held,
  `Postcodes.v3.Round.morning`; the version is missing or needless exactly
  as for a type (`package.version_needed`, `package.version_unneeded`), and
  the type must be one the package makes public. The same holds wherever a
  value is written: in a body, a constant, a test's `fakes:`, a variant
  built with its fields (`Postcodes.v3.Round.shared { ... }`) and a
  `match` arm's pattern, whose names resolution checks as a value's; a pattern resolution refuses leaves
  its arm's case unknown, so the `match` isn't also reported as not
  covering it. The enum written alone, `Postcodes.Round`, is
  `type.not_a_value` naming the enum, not the package.

- **A package's failure in an outcome `match`.** An app's `match` on a
  provider call, a package action or a library package's function names
  the package's failure in its arm as `fails` and `attempt` write it,
  through the package, `AcmeCouriers.SlotTaken ->`, and through the
  package and its version while two are held,
  `Postcodes.v3.InvalidPostcode ->`; an arm it misses is named the same
  way. The version is missing or needless exactly as for a type, and an
  arm resolution refuses leaves its failure unknown, so the `match`
  isn't also told it misses one. Inside its own code a package still
  names its failures bare.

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
| Provider calls, decoding, `wire_parts:` and retries | Built, with the provider's request ID from `request_id_header:` on each call's span ([How provider calls are made](#how-provider-calls-are-made)). |
| A provider's failures read by `wire_status:` and `wire_name:` ([A provider's failures](#a-providers-failures)) | Built. |
| Encodings for quantities, money in major units, `Bool`, durations, percentages and `LocalTime` ([The built-in encodings](#the-built-in-encodings-wire)) | Built: `Wire.number` and `Wire.text` with `unit:` on a quantity, on `Money` whose type fixes its currency, in major units and refusing more places than the currency has as `too_many_places`, and on a `Bool`; `Wire.seconds`, `Wire.milliseconds`, `Wire.percent`, `Wire.decimal_fraction` and `Wire.hours_minutes`; a fraction of a second read by `Wire.unix_seconds`; each value read checked against its type's `min:` and `max:`; on a call's input, its answer and a webhook's event, interpreted and compiled ([Quantities and money sent as bare numbers](#quantities-and-money-sent-as-bare-numbers)). |
| Walking a list operation's pages with `batches.each` or a file helper's write ([Pages of results](#pages-of-results)) | Built: both walk the list a page at a time, and a `batches.each` whose `each:` action makes outside calls takes it one item at a time, by each item's `id` ([Jobs and events](12-jobs-and-events.md#items-that-make-outside-calls)). |
| No transaction open during a call, and several changing calls in one action | Built. |
| Fakes, recordings and provider calls faked in development | Built. |
| The contract run, `jadpo test --kind contract` ([Tests and fakes](#tests-and-fakes)) | Built: the tests that reach a provider operation, each call their `fakes:` doesn't script sent through the connection to the provider's sandbox with the settings `jadpo dev` reads, a live or unset connection refused; an unconfirmed written operation no case sends failing the run; each of the app's own integrations' suites taken through `--live`; and, with `report_decode_failures: true`, each answer a package from the registry can't decode sent to `POST decode-failures` by its shape; and its weekly run on GitHub, which `jadpo ci init github` writes with each setting it reads named as a repository secret ([The scheduled contract run](#the-scheduled-contract-run)). |
| The `email` capability with SMTP and Resend | Built. |
| The `publishing` capability through a package: `provides/publishing.jadpo`, its suite, and SQS's `SendMessage` ([How a package provides a capability](#how-a-package-provides-a-capability)) | Built. |
| The `documents` capability through a package: `provides/documents.jadpo` and its suite ([How a package provides a capability](#how-a-package-provides-a-capability)) | Built: a PDF read from a `Bytes` field of a JSON answer, or an answer that is the PDF itself, read whole as `Bytes` ([Decoding](#decoding)), as Gotenberg's package, run as a service, answers. |
| Package actions, subscribers, recipes and polls | Built. |
| Webhooks as events, replies, handshakes, queues through a package, the Cloudflare Queues driver and the Kafka driver | Built, with the provider's request ID from `webhooks: { request_id_header: }` on a signed delivery's request ([How webhooks are received](#how-webhooks-are-received)). |
| Services (`runs:`) | Built: a package's `runs:` (`image:` pinned by digest, `port:`, `asks:`), a connection's `outbound:` grants and `connection.asks_not_granted`, the network report's and record's service and its granted hosts, `PackageChange.service_image` and `NetworkChange.host_added` for them, and `jadpo dev` starting each service through the Docker-compatible API on a network of the app's own with the three settings, once its image is accepted, and handing the connection its address, while tests keep their fakes ([How `jadpo dev` runs a service](#how-jadpo-dev-runs-a-service)); `jadpo build` writing a native deployable's `compose.yaml`, the deployable starting its services before it listens, using one Compose already runs, supervising them, starting one that stops again and removing what it started, its services' output and what it did in its log and OpenTelemetry logs, `jadpo services` asking `jadpo dev` or a deployable through its control socket, and a Workers connection's `host:` for one ([How a native deployable runs its services](#how-a-native-deployable-runs-its-services), [Services on Workers](#services-on-workers)). and each service reaching the hosts `outbound:` grants, and nothing else, through the app's egress gateway ([How a service reaches the hosts it is granted](#how-a-service-reaches-the-hosts-it-is-granted)). |
| OAuth grants | Partly built: `credential: OAuthGrant { }` on a connection, a package's `oauth:` and each operation's `scope:`, `application { grants: { encryption_key: } }`, `jadpo_grants`, and the generated `start`, `callback` and `disconnect` routes, the `state` kept on the server and PKCE, the `update` grant on the owner, revocation at the provider retried by the tick, and erasure, and any other deletion of an owner's record, its cascades included, deleting and revoking its grants; `GET /connections/<name>/status`, whether an owner is connected, under its `read` grant and never giving a token; calling with a grant, `on_behalf_of:` naming the owner, its access token renewed before it expires and once when the provider refuses it, once however many calls race, a rotated refresh token kept, `grant_missing` and `grant_revoked` mapped at the call, and a grant that can act no longer ended with a `GrantRevoked` event; a package's action called through a grant; the disconnection's operation, `<connection>.disconnect(on_behalf_of:)`; `jadpo dev grants add` and a test's `grants:`, interpreted and compiled; a call whose scope the connection doesn't ask for and one that names no owner are errors ("Calling with a grant"). Not built yet: walking a provider's list through a grant with `batches.each`, which is `toolchain.not_built_yet`. |
| A release's facts and change record in `jadpo package check` and `show`, the previous release's examples and tests run against the new code, and `jadpo package verify` with the fingerprints ([How they are worked out](#how-a-releases-facts-change-record-and-fingerprints-are-worked-out)) | Built. |
| [The verifier](#the-verifier): `jadpo package verify --serve`, its sandbox, the check of a commit's files and size, and its container image | Built, and running for the registry on Cloudflare Containers. |
| Publisher trust for third-party git packages | Built: a package from a git repository under none of `packages:`'s `own_sources:` needs an [acceptance](18-records-and-manifest.md#acceptances), as does adding or widening an entry; an entry is `package.own_source_invalid` unless it is a host and a path ending in `/`. |
| The registry protocol: its requests and answers, the log and its proofs, a local registry and the conformance test | Built (`jadpo-registry`). |
| The `jadpo` tool's side of the public registry: `add` and `update` checked against the log, `search`, `audit`, `publish` and `preview` ([How the registry commands work](#how-the-registry-commands-work)) | Built. |
| A package's publisher ([Names and publishers](#names-and-publishers)): `publisher:` in the index, on its surface and in its facts, the bar's `publisher` row, `jadpo package publish` and `verify --publisher`, the verifier's request and the registry's check of a release | Built. |
| [Starting a package](#developing-and-publishing-a-package): `jadpo package new`, and the bar's `licence` row refusing `Licence.proprietary` for `verify` and `publish` | Built. |
| The registry at jadpo.dev: publishing, installing by name, search, yanks, advisories and compatibility runs | Partly built: publishing from a tag, confirming a release with a passkey, automatic release, installing and updating by name with the log's proofs, search by words and by meaning, the written account and the review of each release's diff, yanks and takedowns, urgent releases and advisories, compatibility runs against each Jadpo release, reporting a tag that moves, organisations with several members, successors and reports. Built in `jadpo`, for the registry to use: a verifier image for each pre-release, what `jadpo fix` would change in the verifier's answer, `GET log/signed-head` checked against the keys it holds, and an app's contract run sending `POST decode-failures` the shape of an answer a package can't decode, when the app opts in with `report_decode_failures: true`. Not built yet: compatibility runs against Jadpo's pre-releases, telling a publisher what `jadpo fix` would change, signed heads from jadpo.dev and the key it signs with held in `jadpo`, and keeping and showing an app's reports from its contract runs. Accounts are open to a short list of people for now; anyone can search and install. |
| The WebSocket driver | Built: `Driver.websocket` connections, natively, receiving each text frame as an event and publishing events as frames, a package's public events among them in the device's spelling, with `private_network:`, `authority:` and `tls: false`, a bearer or Basic credential and `protocol:`, `expires_after:`, one server holding each socket by an advisory lock, and reconnecting with pings and jittered waits ([The WebSocket driver](#the-websocket-driver)). |
| The MQTT driver | Built: `Driver.mqtt` connections, natively, MQTT 5 with 3.1.1 as the fallback, receiving each topic filter's messages as events, a level as a field and a bare payload as one, and publishing events to topics built from their fields, a package's events among them in the device's spelling, with `qos:`, `retain:` and `expires_after:`, repeats told by packet identifier, a session the broker keeps for an hour, retained messages once for each subscription, one server holding each session, and reconnecting ([The MQTT driver](#the-mqtt-driver), [How the MQTT driver holds its session](#how-the-mqtt-driver-holds-its-session)). |
| The Matter connection and its fabric | Built: `Driver.matter` connections, natively, with `fabric:`, `label:`, `interface:`, `test_devices:` and their checks, devices found on every eligible interface when `interface:` names none, at most one an app (`connection.matter_repeated`); `Matter.Fabric` settings made by `jadpo matter fabric new`, their certificates one chain, the root key kept apart; the device store in the events store; one server holding the fabric by a lock, a check of it unanswered counting as lost, a standby not ready taking it over within ten seconds, and a controller that stopped started again, on `jadpo dev` and a built native deployable alike; one deployable reaching the connection (`deployable.matter_shared`), a deployable's plan keeping it only when its routes, subscribers or schedules reach it, and the controller built only into a deployable whose plan keeps it, and a Workers deployable that reaches it refused (`deployable.target_unsupported`); the network report, `/health/ready`, the manifest's `one_server` and `jadpo dev`'s stand-in ([Matter devices](#matter-devices)). |
| Pairing and removing a Matter device on the network | Built: `home.devices.pair`, `get`, `list` and `remove`, natively, and `jadpo matter pair`, `devices` and `remove`; pairing from a device's manual code or its QR code's text, a `Matter.SetupCode` never kept, logged or shown, one pairing at a time, each device's attestation checked as it pairs and kept as its `attestation`, Jadpo's own access-list entry, the fabric's label, its endpoints and basic information read into its `Matter.Device`; `Matter.DeviceAdded`, `Matter.PairingFailed` and `Matter.DeviceRemoved`; the `pairing` record and its clean-up once the fail-safe has passed, a pairing stopped by the server's stopping failed `interrupted`; removal with `forget:`, an interrupted one finished or put back, `left` only for a device that says so over an authenticated session, node ids never reused, even after a restore; `type.matter_endpoint_made`; and the route check for a device behind a border router, naming the host's settings; against the test rig's virtual devices, a light, a plug, a metering plug, a thermostat, a radiator valve and a temperature and humidity sensor ([Pairing Matter devices](#pairing-matter-devices)). |
| Matter device attestation | Partly built: the controller's check of a device's certificate chain, its revocation, its signature of a fresh challenge and its product's certification against the trust store each release carries, run as each device pairs, each failure refused with its reason and the result kept as the device's `attestation`; a warning when its revocation list couldn't be read; the store's production half read from the CSA's ledger as a release step and its test half from the CSA's published test credentials, a stale store failing a release; test devices only with `test_devices: true`, and `PolicyChange.matter_test_devices` ([Attestation](#attestation), [The trust store](#the-trust-store)). Not built yet: a certified device's attestation checked against the production half with the device in hand. |
| Pairing a new Matter device over Bluetooth | Partly built: `wifi:` and `thread:` and their checks; finding a device out of its box over Bluetooth, through BlueZ on Linux and CoreBluetooth on a Mac, at the same time as on the network; Matter's transport over Bluetooth; the Wi-Fi or Thread network given once the device is attested, and the device then found on it; `no_network` for one that needs a network the connection doesn't have; against the test rig's virtual device out of its box, over a stand-in for the radio and, on Linux, over the kernel's virtual Bluetooth controllers ([Pairing a new device](#pairing-a-new-device)). Not built yet: the same with a device in hand, on a Mac with Apple's profile. |
| Sharing a Matter device, and a fabric's new intermediate key | Built: `jadpo matter share`, opening a device's pairing window for another app with a new code each time, replacing the window Jadpo opened before and leaving one another app opened; `jadpo matter fabric rotate`, signing a new intermediate key and Jadpo's own certificate with the root key and replacing the setting whole, every device answering the old setting and the new ([Sharing a device, and its access](#sharing-a-device-and-its-access)). |
| Matter commands, reads and writes | Built: each cluster's calls on the connection; the Matter failures; commands that set a value marked safe to repeat, and those that step one unkeyed; a delivery parked whenever such a one's outcome is lost; `timeout:` and `rate_limit:`; the command log, written before each command is sent and ended for one whose sender is gone, `audit:` and `Matter.CommandRecorded` ([Controlling Matter devices](#controlling-matter-devices)); `jadpo dev`'s development fabric and `jadpo matter simulate`, and a test's simulated fabric, `make.Matter.Device`, the connection's fake and `.requests` ([Matter in development and tests](#matter-in-development-and-tests)). |
| Matter device reports | Built: a Matter connection in `receiving:`, its events and its keys checked (`receiving.invalid`); one subscription for each device covering the clusters `receiving:` lists, its descriptor and its basic information, `min_interval:`, held to, `max_interval:` and the device's own choice; values the specification doesn't allow left out; each change emitted as its cluster's `Changed` event in the transaction that keeps the state, its id from the device's data version; a subscription opened again with a new session, after a wait that doubles to a minute; reachability with `Matter.ReachabilityChanged`, `Matter.DeviceChanged`, and `Matter.DeviceRemoved` for a device that left by itself; and a simulated device's reports on `jadpo dev` ([What devices report](#what-devices-report), [Subscriptions](#subscriptions)). |
| Thread through a border router on the network | Built: `thread: { dataset: }` and `Matter.ThreadDataset` settings, pasted and checked, made with `--generate`, or read from a border router with `jadpo thread dataset fetch`, against OpenThread's own border router over a simulated radio; and a Thread device out of its box paired with them, against the test rig's virtual device ([Through a border router on your network](#through-a-border-router-on-your-network)). |
| A Thread radio of Jadpo's own | Built: `thread: { radio: }`, on Linux and macOS: OpenThread over a radio co-processor speaking Spinel on USB, forming or joining a network by its dataset as a router, the firmware check, a radio lost and found again, and `jadpo thread`; devices registering with Jadpo, a Thread device paired out of its box onto that network, and its commands and reports through the radio; and a device found both ways reached through the radio, and over IP while that can't; all against OpenThread's simulated radio ([Through a radio of Jadpo's own](#through-a-radio-of-jadpos-own), [Both at once](#both-at-once)). |
| Jadpo as a Thread border router | Partly built: `border_router: true` and its checks, and `NetworkChange.border_router`; a build for another system than Linux refused, and the permissions listed by `jadpo build` and checked as the deployable starts; its network interface; the Thread network's address range, a route to it on the home's network, and a range for that one when no router gives it one, settled with other border routers and taken back as the app stops; the Matter devices registered with Jadpo, published by mDNS; what Matter needs passed on between the two networks, with NAT64; and `jadpo thread` and the log saying so ([Jadpo as a border router](#jadpo-as-a-border-router)). Not done yet: its security review, and a trial with a real radio and devices. |
| Importers other than OpenAPI | Not built yet. |
| Choosing a provider when deploying | Not built yet. |
| Erasure at providers | Built: the package's and the connection's `erasure:` are read and checked, a connection that can't erase what it receives needs an `ErasureNotPossible` acceptance, and a generated subscriber calls each provider after the commit ([Erasure at providers](15-personal-data.md#erasure-at-providers)). |

### Mistakes not reported yet

Every mistake this page specifies is reported. They have examples under
[Errors](#errors): the digest and the lock, an `emails/` folder, the
index's keys, `provider.jadpo`'s keys, `hosts:` with `runs:`, reserved
and taken names, a `provide` mapping that computes a value or names no
capability a package fills (`package.provider_invalid`), a resource and
an action of one name and a public action that emits
(`package.action_invalid`), subscribing to a non-public event
(`package.not_public`) and package code reading the app
(`package.reads_app`) under "Package errors"; a
surface that differs at install, a link in CI and a call another app
makes that a change breaks under "Installing errors"; a decoder that fails on a recording and a field's `decode:` and
`encode:` that don't round-trip under "Recording errors"; a connection's
keys, a host a service asks for that its connection doesn't grant, and a
call through an OAuth grant outside its connection's scopes or naming no
owner, under "Connection errors". A service image not yet accepted is
`acceptance.missing` for `PackageChange.service_image`
([Acceptances](18-records-and-manifest.md#acceptances)). The rule that nothing public reaches
something private is `visibility.public_reaches_private`
([Project layout and modules](01-project-layout-and-modules.md)), and
several changing calls in the wrong place are the `step.` errors of
[Background work](12-jobs-and-events.md) and `effect.call_in_loop`
([Logic](03-logic.md)).

## Errors

### Package errors

> Mistakes in the package format, its names and the lock. Each example
> is checked as an installed package in `packages/` or as the app's own
> integration in `shared/providers/`.

An installed library package, locked by its digest, used through its name
from the app's own code:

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

The app's own integration in `shared/providers/`, in exactly the package
format, needs no lock:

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

> The installing commands report these, and change
> nothing when they do; `jadpo check` and `jadpo test` report a link in
> CI, and `jadpo check` a call another app makes that a change breaks. Like the publishing errors below they come from running a command,
> so [Command errors](14-tooling.md#command-errors) lists them too.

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
