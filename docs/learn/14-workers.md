# Deploying to Cloudflare Workers
<!-- topic: learn-workers -->

Cloudflare Workers runs your code on Cloudflare's network, close to
whoever calls it, with no server of your own to look after. On this
page you build the todo app as a Worker and deploy it. The app is the
same as on page 13; only `app.jadpo` changes.

## What you need

- **A Cloudflare account.** Check Cloudflare's pricing page for which
  plan includes Workers and Hyperdrive (below).
- **Wrangler**, Cloudflare's command-line tool for Workers. It needs
  Node.js, and you run it with `npx wrangler`, which fetches it the first
  time. `npx wrangler login` opens your browser, where you sign in to
  Cloudflare and allow Wrangler to manage Workers in your account.
- **A PostgreSQL database reachable from the internet**, such as one a
  hosted PostgreSQL provider gives you. The database on your own machine
  from page 13 won't do, because Cloudflare can't reach it.

## Say what to build

`app.jadpo`, changed. The `limits` connection, `rate_limits:` and `deployables:` are new.

```jadpo check project=learn-todo-14 file=app.jadpo
use todos/entities { User }

application {
    display_name: "Todos"
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        limits: {
            driver: Driver.cloudflare_rate_limits
            namespace: 1001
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
        from: config.mail_from
    }
    rate_limits: {
        store: limits
    }
    deployables: {
        web: {
            serves: [main]
            runs: [Trigger.subscribers]
            target: Target.wasm
        }
    }
}

principal {
    user: {
        subject: User.email
    }
}
```

| Line | What it does |
|---|---|
| `limits: {` | Names a connection for counting requests. |
| `driver: Driver.cloudflare_rate_limits` | Has Cloudflare keep the counts. |
| `namespace: 1001` | A number you choose. Cloudflare needs an id for each limit, and Jadpo numbers them from this one. |
| `rate_limits: {` | Says where to count requests, such as how many sign-in emails one address has asked for. |
| `store: limits` | Counts them through the `limits` connection. |
| `deployables: {` | Lists the programs the app is built into. |
| `web: {` | Names one of them `web`. |
| `serves: [main]` | Makes it answer the routes of the API called `main`. |
| `runs: [Trigger.subscribers]` | Makes it also do the work the app leaves for after a request. |
| `target: Target.wasm` | Builds it for Workers. |

Until now there was one deployable, a server program, which Jadpo calls
`app`. Two of these lines are here because a Worker differs from it:

- A server program counts requests in its own memory. A Worker runs in
  many places at once, so Cloudflare keeps the count.
- The sign-in email is sent after the request that asked for it has
  finished. A server program does work like that by itself, and a Worker
  has to be told to.

## Build it

```sh
jadpo build
```

```text
  worker: build/target/web/wrangler.json
  module: build/target/web/web.wasm
  size: 7.2 MB, 2.6 MB gzipped
  database: DATABASE_URL through Hyperdrive, no id
  build: b_5e7729bfe6b8
  serves: main
  runs: subscribers
  commit: none
  settings: DATABASE_URL, MAIL_FROM, MAX_DUE_AHEAD, SITE, SMTP_HOST, SMTP_PASSWORD, SMTP_USERNAME

alert: `DATABASE_URL` has no Hyperdrive id: create one with caching off and build with it in `JADPO_HYPERDRIVE_DATABASE_URL`
alert: Built from files git doesn't track: no commit explains its events

built: web, wasm in 32.7 s

next: jadpo migrate apply  it starts only once its database has every migration
```

`build/target/web/` now holds the Worker: the WebAssembly module, the
JavaScript that loads it, and `wrangler.json`, Wrangler's description of
the Worker. It names the Worker after your project's folder, names
`SMTP_PASSWORD` as a secret the Worker needs, since it has no default,
and lists the two limits Jadpo counts, numbered from your `namespace:`:

```text
  "name": "todo-app-web",
  ...
  "secrets": { "required": ["SMTP_PASSWORD"] },
  "hyperdrive": [{ "binding": "DATABASE_URL" }],
  ...
  "ratelimits": [
    {
      "name": "LIMITS_120_PER_60S",
      "namespace_id": "1001",
      "simple": { "limit": 120, "period": 60 }
    },
    {
      "name": "LIMITS_600_PER_60S",
      "namespace_id": "1002",
      "simple": { "limit": 600, "period": 60 }
    }
  ]
```

## Connect the database through Hyperdrive

A Worker doesn't keep a connection to your database open between
requests, and opening one for every request is slow. Hyperdrive is
Cloudflare's service that keeps connections to your database open and
hands one to each request. The build's alert says it has no Hyperdrive
id yet.

Create a Hyperdrive for your database, with caching off: a cache could
answer a read with data that has since changed. Load the database's
address from your settings file, so it isn't typed into your shell:

```sh
(set -a; . ~/todo-app.env; npx wrangler hyperdrive create todos \
  --connection-string="$DATABASE_URL" --caching-disabled)
```

Wrangler prints the new Hyperdrive's id. Build again with it:

```sh
JADPO_HYPERDRIVE_DATABASE_URL=<the id Wrangler printed> jadpo build
```

## Deploy

Apply the migrations to the database, as on page 13:

```sh
(set -a; . ~/todo-app.env; jadpo migrate apply)
```

A hosted provider's address often ends in settings such as
`?sslmode=require`. Remove them: Jadpo refuses an address that sets TLS
itself, since its connection decides, and it always uses TLS to a database
on another machine. Use the provider's direct address, not its pooled one.

On Workers, settings are kept by Cloudflare, as the Worker's secrets.
`jadpo config push` asks Cloudflare which settings the Worker already
has, then asks you for each one it lacks, at a prompt that hides a
secret, and stores them. A setting with a default keeps it unless you
name it with `--set`, as these three need other values in production.
Then deploy:

```sh
jadpo config push --workers web --set site --set smtp_host --set mail_from
cd build/target/web
npx wrangler deploy
```

Wrangler prints the Worker's address. It answers the same health check
and routes as the server program, at that address. Cloudflare lets a
Worker reach a mail server on port 587, the port the SMTP connection
uses unless you give it another.

## What comes next

You've finished the path. The [primer](../primer.md) is a one-page summary of the
language to keep beside you, and the reference has every rule. The
teaching projects in the `jadpo` repository's `examples/` folder show
the rest: background work, other services, money, time zones and more.

Read more in the reference: [A Workers deployable](../language/14-tooling.md#a-workers-deployable),
[Declared deployables](../language/14-tooling.md#declared-deployables)
and [Rate limits on Workers](../language/16-built-in-services.md#rate-limits-on-workers).
