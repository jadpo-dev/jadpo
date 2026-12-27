---
title: Built-in services
area: 16
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Built-in services
<!-- topic: built-in-services -->

Jadpo gives your app some common backend features itself, so you don't
install a library or write your own. Each is part of Jadpo's runtime and runs
inside your app's process, never as a separate container. Some reach an outside
service, such as a mail provider, through a connection you declare in
`app.jadpo`. Each has one page: what it's for and how to use it, then its exact
rules last.
[How packages, connections, capabilities and services fit together](11-integrations.md#how-packages-connections-capabilities-and-services-fit-together)
says how the pieces relate.

A feature is built in only when the compiler gains something by knowing
about it: a mistake becomes a compile error, a test or a report is
generated, policy or erasure reaches it, or the runtime does the work
with nothing for you to write. Saving a library install isn't enough.
[What isn't built in](#what-isnt-built-in) says why each service is here, and
where you set it up.

## Capabilities the built-in services use
<!-- topic: built-in-service-capabilities (was capabilities-on-this-page) -->

A capability is a job Jadpo does through an outside service, such as
sending email, that any provider can fill. You choose the provider by
naming a connection in `app.jadpo`, and your code stays the same whichever
you choose ([Capabilities](11-integrations.md#capabilities)). Each
capability the built-in services use, and the whole of its job:

| Capability | The whole job | Filled by |
|---|---|---|
| `files` | Put, read, delete, signed links and upload slots, multipart ones included | The S3 driver (any S3-compatible service); the disk driver, native only |
| `email` | Send a Jadpo-rendered `EmailMessage` after commit, attachments included | The SMTP driver; a mail package, such as Resend's |
| `documents` | Turn the HTML Jadpo renders into a PDF | A container package (Gotenberg) or a hosted API's package (DocRaptor, PDFShift) |
| `search` | Upsert, remove, and query by words with equality filters, returning ranked ids | PostgreSQL full-text search, built in; an engine's package |
| `bot_check` | Check a token: pass or fail | A package (Turnstile, hCaptcha, reCAPTCHA) |
| `scanning` | Scan an uploaded file: clean or infected | A ClamAV container package or a scanning API's package |
| `publishing` | Deliver chosen events outward, and outgoing webhooks | `Driver.webhook`, one address; `Driver.kafka`, a topic, `Driver.websocket`, a device's socket, and `Driver.mqtt`, a broker's topics, natively; `Driver.cloudflare_queues`, a queue, on Workers; packages later ([Publishing events outward](12-jobs-and-events.md#publishing-events-outward)) |
| `receiving` | Fetch messages from a queue, the inbound twin of `publishing` | Packages; built-in drivers for Cloudflare Queues on Workers, and Kafka, WebSockets and MQTT natively ([Where events travel](12-jobs-and-events.md#where-events-travel)) |

[Capabilities](11-integrations.md#capabilities) lists the others, such as
the database, the cache, schedules and `ai`, and what isn't a capability:
SMS, event delivery, and telemetry, which has its own `telemetry:`
section ([Telemetry](#telemetry)). Each capability has a local driver for
development, one fake for tests
([Provider calls and capabilities in tests](13-testing.md#provider-calls-and-capabilities-in-tests))
and a conformance suite that a package filling it must pass.

The table gives each capability's whole job, and not all of it works yet.
`scanning` isn't built, and `documents` reads a PDF only
from a JSON answer ([What is built](#what-is-built)).

## Feature flags
<!-- topic: feature-flags -->

[Ship a change behind a flag](../guides/13-ship-a-change-behind-a-flag.md) does the whole job, start to finish.

A feature flag lets you ship code switched off, then turn it on for some
users, a share of users, or everyone, without a deploy. Its state is in your
app's PostgreSQL database, in a table Jadpo owns. Each server holds a copy in
memory and rereads it at most every five seconds, so a change applies within
ten seconds and reading a flag runs no query. A percentage rollout is a hash of
the flag's name and the user's `id`, so the same user always gets the same
answer.

A flag is temporary. You add it with an `expires:` date, roll the change out,
and remove the flag once everyone has one value; `jadpo check` fails once a
flag is past its date, so none stays by accident. The dates here are far ahead
only so these examples never expire. In your app, pick one a few weeks or
months off.

You declare every flag once, with its type, its default, its owner and the date
it expires. `flags.jadpo`, at the root of the project:

```jadpo check project=feature-flags file=flags.jadpo
flags {
    /// The one-page checkout replacing the three-step form.
    new_checkout: Bool {
        default: false
        owner: "payments"
        expires: "2099-01-31"
    }
}
```

```jadpo check project=feature-flags file=app.jadpo hidden
application {}
```

`flags { }`, `Bool` and its settings are built into Jadpo. `new_checkout` is
your name for the flag and `"payments"` whoever answers for it. The `///`
comment above a flag is its description, as for every declaration. `app.jadpo`
needs nothing for it: a project's one database holds the flags.

An action reads it as `flags.new_checkout`. `CheckoutSteps` is a type of your
app, since an action's result is always a named type.

`domains/ordering/types/checkout_steps.jadpo`:

```jadpo check project=feature-flags file=domains/ordering/types/checkout_steps.jadpo
/// How many pages the checkout takes.
type CheckoutSteps = Int {
    min: 1
    max: 3
}
```

`domains/ordering/actions/checkout_page_count.jadpo`:

```jadpo check project=feature-flags file=domains/ordering/actions/checkout_page_count.jadpo
use ordering/types { CheckoutSteps }

/// How many pages this customer's checkout takes.
action checkout_page_count() -> CheckoutSteps {
    if (flags.new_checkout) {
        return 1
    }
    return 3
}
```

Code reads a flag in actions and in a route's `run:` arguments. Functions and
queries can't read one (`flag.read_context`), so you pass them its value as a
parameter. As with `clock.now`, the value is fixed for the whole operation, so
one request never sees a flag change halfway through.

Every read needs a test for each value, and a test chooses the value with
`flags:`.

`domains/ordering/actions/checkout_page_count.test.jadpo`:

```jadpo check project=feature-flags file=domains/ordering/actions/checkout_page_count.test.jadpo migrate=initial
test "the three-step form is shown by default" {
    assert checkout_page_count() == 3
}

test "the new checkout takes one page" {
    flags: {
        new_checkout: true
    }
    assert checkout_page_count() == 1
}
```

On a first run, `jadpo migrate new initial` writes the migration and `jadpo
records update` the records, as `jadpo check`'s `next:` lines say. Commit what
they write.

### A flag with named values

```jadpo check project=feature-flags-enum file=app.jadpo hidden
application {}
```

A flag is a `Bool`, or an enum whose variants carry no data. An enum names its
values, so it suits comparing two layouts as well as choosing among more.

`domains/ordering/types/checkout_layout.jadpo`, a type of your app:

```jadpo check project=feature-flags-enum file=domains/ordering/types/checkout_layout.jadpo
/// How the checkout's form is laid out.
type CheckoutLayout = Enum {
    classic
    single_column
}
```

`flags.jadpo`, with `checkout_layout` and its `use` line new:

```jadpo check project=feature-flags-enum file=flags.jadpo
use ordering/types { CheckoutLayout }

flags {
    /// The one-page checkout replacing the three-step form.
    new_checkout: Bool {
        default: false
        owner: "payments"
        expires: "2099-01-31"
    }

    /// Which layout the checkout uses while we compare two.
    checkout_layout: CheckoutLayout {
        default: CheckoutLayout.classic
        owner: "payments"
        expires: "2099-12-15"
    }
}
```

`domains/ordering/actions/layout_shown.jadpo`:

```jadpo check project=feature-flags-enum file=domains/ordering/actions/layout_shown.jadpo
use ordering/types { CheckoutLayout }

/// The layout this customer's checkout uses.
action layout_shown() -> CheckoutLayout {
    return flags.checkout_layout
}
```

`domains/ordering/actions/layout_shown.test.jadpo`, a test for each variant:

```jadpo check project=feature-flags-enum file=domains/ordering/actions/layout_shown.test.jadpo migrate=initial
use ordering/types { CheckoutLayout }

test "the classic layout is shown by default" {
    assert layout_shown() == CheckoutLayout.classic
}

test "a test can give the single-column layout" {
    flags: {
        checkout_layout: CheckoutLayout.single_column
    }
    assert layout_shown() == CheckoutLayout.single_column
}
```

### Changing a flag

A flag's current state lives in your app's own database, in a table Jadpo
owns, `jadpo_flags`, in the database `application { flags: { store: } }`
names, or the only one there is. With several databases and none named,
the flags are `flag.store_required`. You change it while the app runs,
with `jadpo flags` against that database
([`jadpo flags`](14-tooling.md#jadpo-flags)). Each change is logged with
who made it: the name the operator's machine gives and the database role
that made it. Whoever may write to the database may change a flag, as
for every operator command; Jadpo has no operator accounts of its own.

Each server holds the flag values in its own memory and refreshes them
every few seconds, so a change applies within ten seconds. Flags are
never held in the cache. If the database can't be read, each server
keeps the last values it had, or the defaults, so reading a flag never
fails a request.

Flags aren't a capability, and no outside flag service fills them.

```text
jadpo flags set new_checkout --users 0192f1c4-7a3e-7c1d-9b2a-5e6f7a8b9c0d --percent 10
jadpo flags set checkout_layout --split classic=50,single_column=50
jadpo flags list
```

The database is found as `jadpo schedules` finds its own: the one
`--url` names, else the address its connection's setting gives, else a
running `jadpo dev`'s. There is no `--env` flag: an environment is its
configuration, so production's flags are changed with production's
address.

### Who gets which value

The first rule that matches wins:

1. Named users get a fixed value.
2. Named tenants get a fixed value, on a flag decided by tenant in place
   of rules 1 and 3 ([A flag for each tenant](#a-flag-for-each-tenant)).
3. A percentage of users, chosen by a stable hash of the flag's name and
   the user's `id`. The same user always gets the same answer, raising 10%
   to 20% keeps the first 10% in, and each flag picks a different 10%.
4. Everyone else gets the flag's current value, at first its `default`.

The runtime knows the caller, as it does for policy, so you don't pass
it. Schedules and subscribers have no caller
([Policy and background work](09-policy.md#policy-and-background-work)), so they get the
everyone value. An action that needs a user's variant later puts the
value in the event it emits.

### A flag for each tenant

In an app shared by customer companies, a change is often turned on for a
company rather than for a person, so that everyone in it sees the same
thing. A request carries no company of its own
([Tenancy](09-policy.md#tenancy)), so such a flag says it is decided by
tenant, and each read names the company it is for.

Here invoices belong to a `Company`, the app's tenant; the rest of the
app, its members, memberships and routes, is as
[Tenancy](09-policy.md#tenancy) builds one. `flags.jadpo`:

```jadpo check project=feature-flags-tenant file=flags.jadpo
flags {
    /// Invoices laid out by the new template.
    new_invoices: Bool {
        default: false
        owner: "billing"
        expires: "2099-01-31"
        by: FlagKey.tenant
        client: true
    }
}
```

```jadpo check project=feature-flags-tenant file=app.jadpo hidden
use billing/entities { Member }

application {}

principal {
    user: {
        subject: Member.handle
    }
}
```

```jadpo check project=feature-flags-tenant file=authentication.jadpo hidden
authentication {
    api_token: {}
}
```

```jadpo check project=feature-flags-tenant file=policy.jadpo hidden
use billing/entities { Company }
use billing

policy {
    tenant: Company
    actions: {
        billing.found_company: [Access.authenticated]
    }
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/types/handle.jadpo hidden
type Handle = Text {
    min_length: 3
    max_length: 40
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/types/label.jadpo hidden
type Label = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/types/company_role.jadpo hidden
/// What a member may do in a company.
type CompanyRole = Enum {
    owner
    viewer
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/types/invoice_layout.jadpo hidden
/// How an invoice is laid out.
type InvoiceLayout = Enum {
    classic
    banded
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/types/invoice_view.jadpo hidden
use billing/entities { Invoice }
use billing/types { InvoiceLayout }

/// An invoice as its company's members see it.
type InvoiceView = Output {
    pick: [Invoice.id, Invoice.title]
    printed_as: InvoiceLayout?
    appears_in: InvoiceLayout
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/failures/handle_taken.jadpo hidden
type HandleTaken = Failure {
    kind: FailureKind.conflict
    message: "That handle is taken."
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/entities/member.jadpo hidden
use billing/types { Handle }

/// Someone who signs in.
entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
        tenant: Tenancy.shared
    }
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/entities/company.jadpo hidden
use billing/types { CompanyRole, Label }

/// A customer: the tenant every other record belongs to.
entity Company {
    id: Uuid
    name: Label

    policy: {
        read: [CompanyRole.owner, CompanyRole.viewer]
    }
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/entities/company_membership.jadpo hidden
use billing/entities { Company, Member }
use billing/types { CompanyRole }

/// A member's role in a company.
entity CompanyMembership {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    member_id: Member.id {
        on_delete: OnDelete.cascade
    }
    role: CompanyRole

    membership: {
        scope: company_id
        member: member_id
        role: role
    }

    policy: {
        create: [CompanyRole.owner]
        read: [CompanyRole.owner, member_id]
    }
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/entities/invoice.jadpo hidden
use billing/entities { Company }
use billing/types { CompanyRole, InvoiceLayout, Label }

/// A bill sent to a customer of a company.
entity Invoice {
    id: Uuid
    company_id: Company.id {
        on_delete: OnDelete.cascade
    }
    title: Label
    printed_as: InvoiceLayout?

    policy: {
        create: [CompanyRole.owner]
        read: [CompanyRole.owner, CompanyRole.viewer, Access.system]
        update: [Access.system]
    }
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/events/invoice_raised.jadpo hidden
use billing/entities { Company, Invoice }

/// An invoice was raised.
type InvoiceRaised = Event {
    invoice_id: Invoice.id
    company_id: Company.id
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/actions/register.jadpo hidden
use billing/entities { Member }
use billing/types { Handle }
use billing/failures { HandleTaken }

/// Signs a new member up; anyone may.
action register(handle: Handle) fails HandleTaken -> Member {
    return attempt Member.create {
        set: {
            handle: handle
        }
        conflict: {
            Member.handle: HandleTaken
        }
    }
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/actions/found_company.jadpo hidden
use billing/entities { Company, CompanyMembership }
use billing/types { CompanyRole, Label }

/// Starts a company with its founder as its owner.
action found_company(name: Label, founder: Principal.user) -> Company {
    var company: Company = Company.create {
        set: {
            name: name
        }
    }
    var owner: CompanyMembership = CompanyMembership.create {
        set: {
            company_id: company.id
            member_id: founder.id
            role: CompanyRole.owner
        }
    }
    assert owner.role == CompanyRole.owner
    return company
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/actions/add_member.jadpo hidden
use billing/entities { Company, CompanyMembership, CompanyNotFound, Member, MemberNotFound }
use billing/types { CompanyRole }

/// Gives a member a role in a company; only its owners may.
action add_member(
    company_id: Company.id,
    member_id: Member.id,
    role: CompanyRole
) fails CompanyNotFound, MemberNotFound -> CompanyMembership {
    return attempt CompanyMembership.create {
        set: {
            company_id: company_id
            member_id: member_id
            role: role
        }
    }
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/actions/raise_invoice.jadpo hidden
use billing/entities { Company, CompanyNotFound, Invoice }
use billing/types { InvoiceView, Label }
use billing/actions { choose_layout }
use billing/events { InvoiceRaised }

/// What raising an invoice takes.
type RaiseInvoice = Input {
    company_id: Company.id
    title: Label
}

/// Raises an invoice; it is printed in a subscriber.
action raise_invoice(input: RaiseInvoice) fails CompanyNotFound -> InvoiceView {
    var invoice: Invoice = attempt Invoice.create {
        set: {
            company_id: input.company_id
            title: input.title
            printed_as: none
        }
    }
    emit InvoiceRaised {
        invoice_id: invoice.id
        company_id: invoice.company_id
    }
    return InvoiceView {
        id: invoice.id
        title: invoice.title
        printed_as: invoice.printed_as
        appears_in: choose_layout(invoice)
    }
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/actions/print_invoice.jadpo hidden
use billing/entities { Invoice, InvoiceNotFound }
use billing/types { InvoiceLayout }
use billing/actions { choose_layout }

/// Prints an invoice in its company's layout.
action print_invoice(invoice_id: Invoice.id) fails InvoiceNotFound -> Unit {
    var invoice: Invoice = attempt Invoice.get(invoice_id)
    var print_as: InvoiceLayout = choose_layout(invoice)
    Invoice.update(invoice) {
        set: {
            printed_as: print_as
        }
    }
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/actions/show_invoice.jadpo hidden
use billing/entities { Invoice, InvoiceNotFound }
use billing/types { InvoiceView }
use billing/actions { choose_layout }

/// An invoice, with the layout it is shown in now.
action show_invoice(invoice_id: Invoice.id) fails InvoiceNotFound -> InvoiceView {
    var invoice: Invoice = attempt Invoice.get(invoice_id)
    return InvoiceView {
        id: invoice.id
        title: invoice.title
        printed_as: invoice.printed_as
        appears_in: choose_layout(invoice)
    }
}
```

```jadpo check project=feature-flags-tenant file=domains/billing/routes/invoices.jadpo hidden
use billing/entities { Invoice }
use billing/types { InvoiceView }
use billing/actions { RaiseInvoice, raise_invoice, show_invoice }

/// A company's invoices.
routes Invoices {
    prefix: /invoices

    /// Raises an invoice.
    POST / {
        input: RaiseInvoice
        output: InvoiceView
        status: SuccessStatus.created
        run: raise_invoice(input)
    }

    /// An invoice, with the layout it is shown in.
    GET /{invoice_id: Invoice.id} {
        output: InvoiceView
        run: show_invoice(invoice_id)
    }
}
```

`domains/billing/actions/choose_layout.jadpo` reads it for the invoice's
company:

```jadpo check project=feature-flags-tenant file=domains/billing/actions/choose_layout.jadpo
use billing/entities { Invoice }
use billing/types { InvoiceLayout }

/// The layout an invoice is printed with, chosen for its company.
action choose_layout(invoice: Invoice) -> InvoiceLayout {
    if (flags.new_invoices(invoice.company_id)) {
        return InvoiceLayout.banded
    }
    return InvoiceLayout.classic
}
```

A subscriber prints each invoice as it is raised, with no caller, and
the read names the company just the same, so the background work gets
that company's value. `domains/billing/subscribers/print_raised.jadpo`
runs `print_invoice`, which loads the invoice and stores the layout
`choose_layout` gives:

```jadpo check project=feature-flags-tenant file=domains/billing/subscribers/print_raised.jadpo
use billing/actions { print_invoice }
use billing/events { InvoiceRaised }

/// Prints each invoice raised.
subscriber print_raised {
    on: InvoiceRaised
    run: print_invoice(event.invoice_id)
}
```

A test's `flags:` gives one value for every company, as it does for
every caller. `domains/billing/actions/choose_layout.test.jadpo`:

```jadpo check project=feature-flags-tenant file=domains/billing/actions/choose_layout.test.jadpo migrate=initial
use billing/entities { Company, CompanyMembership, Member }
use billing/types { CompanyRole, InvoiceLayout, InvoiceView }
use billing/actions { RaiseInvoice, add_member, found_company, raise_invoice, register }

test "an invoice is printed_as and shown in the classic appears_in by default" {
    var ann: Member = attempt register("ann")
    var bob: Member = attempt register("bob")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var viewer: CompanyMembership = attempt add_member(northwind.id, bob.id, CompanyRole.viewer)
    assert viewer.role == CompanyRole.viewer
    var first_bill: InvoiceView = attempt raise_invoice(
        RaiseInvoice {
            company_id: northwind.id
            title: "March"
        }
    )
    var seen: Response = request {
        method: HttpMethod.get
        path: "/invoices/{invoice_id}"
        params: {
            invoice_id: first_bill.id
        }
        as: Principal.user(bob)
    }
    assert seen.status == 200
    assert seen.output == InvoiceView {
        id: first_bill.id
        title: "March"
        printed_as: InvoiceLayout.classic
        appears_in: InvoiceLayout.classic
    }
}

test "a company given the new invoices has them printed_as and shown in it" {
    flags: {
        new_invoices: true
    }
    var ann: Member = attempt register("ann")
    var northwind: Company = found_company("Northwind", Principal.user(ann))
    var first_bill: InvoiceView = attempt raise_invoice(
        RaiseInvoice {
            company_id: northwind.id
            title: "March"
        }
    )
    assert first_bill.appears_in == InvoiceLayout.banded
    var seen: Response = request {
        method: HttpMethod.get
        path: "/invoices/{invoice_id}"
        params: {
            invoice_id: first_bill.id
        }
        as: Principal.user(ann)
    }
    assert seen.status == 200
    assert seen.output == InvoiceView {
        id: first_bill.id
        title: "March"
        printed_as: InvoiceLayout.banded
        appears_in: InvoiceLayout.banded
    }
}
```

- **The read names the tenant.** `flags.new_invoices(<tenant id>)` takes a
  value of the tenancy reference's type, `Company.id`. Reading a flag
  decided by tenant without one, or naming a tenant on a flag decided by
  user, is an error, [`flag.tenant_read`](../errors/flag.tenant_read.md),
  naming the flag's `by:`. `by: FlagKey.user` is the default, and
  `FlagKey.tenant` needs a `tenant:` in root policy. A route's `run:`
  can't pass one, since a `run:` argument names no company: the action
  it runs reads it.
- **Who gets which value.** Named tenants first, then a percentage of
  tenants, by a stable hash of the flag's name and the tenant's `id`, then
  everyone. There are no named users, so everyone in a company always
  gets the same value, whoever is signed in.
- **Background work gets it too.** A subscriber or a schedule names the
  tenant it works for as any read does, so it gets that company's value
  rather than everyone's.
- **Changing it.** `jadpo flags set new_invoices --tenants <id> --percent
  10` names companies by `id` and rolls out to a share of them; `--tenants`
  on a flag decided by user is refused, and so is `--users` on one decided
  by tenant, since nothing would read it.
- **In browsers and apps.** With `client: true`, `GET /flags?tenant=<id>`
  answers a tenant's flags for a caller who belongs to that company, and
  leaves them out otherwise: without `?tenant=`, for a company the caller
  has no membership in, and for one that doesn't exist alike, so a caller
  learns nothing of a company that isn't theirs.
- **Tests.** A test's `flags:` gives one value for every tenant, as it does
  for every caller.

### What the compiler checks

- `flags.new_chekout` is a compile error, `flag.unknown`, like any
  unknown name.
- Every flag read needs a test for each value. A test chooses the value
  with `flags: { new_checkout: true }`, beside `clock:` and `config:`
  ([Test settings](13-testing.md#test-settings)), for every caller in
  the test; a flag it doesn't name has its `default:`. `jadpo check`
  fails until the tests that reach each read cover both `true` and
  `false`, or every variant.
- A flag past its `expires:` date is an error naming its owner,
  `flag.expired`, and you can't decline it. `jadpo check` judges the date against today, and
  `jadpo build` against the commit's date, so rebuilding a merged
  revision is never blocked by a date passing. To keep a flag longer you
  edit the date, so keeping one is a reviewed choice.
- Whether a flag has sat at 100% or 0% is runtime state the compiler
  can't see, so `jadpo flags list` marks those flags "ready to remove":
  every caller has had one value for seven days.

### Removing a flag

`jadpo flags remove new_checkout --keep true` rewrites your source: each
read becomes `true`, the branch that can no longer run goes, the
declaration goes, and test overrides for the removed value are deleted.
Jadpo can do this exactly because it knows every read.

A test that gave the flag a removed value, or left it at a `default:`
that is removed, and reached a read, tested the branch that has gone, so
it goes too; a test that gave it the kept value loses only that line. The
command lists every change file by file, and a removal whose result
wouldn't check is undone, so the project always checks after it. The
flag's row in the database is left: a row no flag has is never read.
`flags { }` stays when its last flag goes, and the tables stay with it
until you drop them ([Removing](#removing)).

### Flags in browsers and apps

A flag with `client: true` is also returned, worked out for the caller,
by a generated `GET /flags` route in the OpenAPI document. Each API gets
one under its prefix, answered for whoever the request signed in as, so
a page reads the values its user gets. A flag without `client: true`
never leaves the server.

```json
{ "new_checkout": true, "checkout_layout": "single_column" }
```

### What flags are not for

Flags are for releasing code. What a customer's plan includes is your
app's data, guarded by policy. A setting that differs between
environments is configuration
([Settings: `config.jadpo`](10-configuration-and-time.md#settings-configjadpo)).

## Rate limits
<!-- topic: rate-limits -->

[Limit how often a route is called](../guides/14-limit-how-often-a-route-is-called.md) does the whole job, start to finish.

A rate limit caps how many requests a caller may make in a period. Every
route has limits by default, so you write nothing to get them: 600 a
minute for each signed-in caller, and 120 a minute for each address on
routes open to anyone. A refused request gets the built-in
`rate_limited` failure: a 429 with a `Retry-After` header
([Rate-limited requests](07-http.md#rate-limited-requests)).

You change a limit with `rate_limit:`, on one route or on an API in
`app.jadpo`, where it is the default for the API's routes. Here a public
form allows five requests a minute from each address. `rate_limit:` and
`RateLimitKey` are built into Jadpo; the route, its types and its action are
your app's, and are all shown below it.

`domains/sales/routes/demo_requests.jadpo`:

```jadpo check project=rate-limits file=domains/sales/routes/demo_requests.jadpo
use sales/types { DemoForm, DemoReceived }
use sales/actions { request_demo }

/// Requests for a demo.
routes DemoRequests {
    prefix: /demo-requests

    /// Asks for a demo, five times a minute from each address.
    POST / {
        authentication: RouteAuthentication.none
        rate_limit: {
            requests: 5
            within: 1m
            by: RateLimitKey.ip
        }
        input: DemoForm
        output: DemoReceived
        status: SuccessStatus.created
        run: request_demo(input)
    }
}
```

```jadpo check project=rate-limits file=app.jadpo hidden
application {}
```

`domains/sales/entities/demo_request.jadpo`, the record it keeps:

```jadpo check project=rate-limits file=domains/sales/entities/demo_request.jadpo
/// Someone asking to see the product.
entity DemoRequest {
    id: Uuid
    company: Text {
        min_length: 1
        max_length: 100
    }

    policy: {
        create: [Access.public]
    }
}
```

`domains/sales/types/demo_form.jadpo`, what the route takes:

```jadpo check project=rate-limits file=domains/sales/types/demo_form.jadpo
use sales/entities { DemoRequest }

/// What someone sends to ask for a demo.
type DemoForm = Input {
    company: DemoRequest.company
}
```

`domains/sales/types/demo_received.jadpo`, what it answers:

```jadpo check project=rate-limits file=domains/sales/types/demo_received.jadpo
use sales/entities { DemoRequest }

/// What someone gets back for asking.
type DemoReceived = Output {
    pick: [DemoRequest.id]
}
```

`domains/sales/actions/request_demo.jadpo`, what it runs:

```jadpo check project=rate-limits file=domains/sales/actions/request_demo.jadpo migrate=initial
use sales/entities { DemoRequest }
use sales/types { DemoForm, DemoReceived }

/// Keeps a request for a demo.
action request_demo(input: DemoForm) -> DemoReceived {
    var demo_request: DemoRequest = DemoRequest.create {
        set: {
            company: input.company
        }
    }
    return DemoReceived {
        id: demo_request.id
    }
}
```

On a first run, `jadpo migrate new initial` writes the migration and `jadpo
records update` the records, as `jadpo check`'s `next:` lines say. Commit what
they write.

This limit's window is a minute, which every store can count. A longer one,
such as `within: 1h`, runs natively and in a Redis store on Workers, but not in
Cloudflare's binding, which counts only 10 or 60 seconds
([Counting on Workers](#counting-on-workers)).

`requests:` is a whole number of at least 1. `within:` is whole seconds
from `1s` to `24h`; a longer allowance is a plan's limit, which is your
app's data ([What isn't built in](#what-isnt-built-in)). Anything else
is `route.rate_limit_invalid`.

An API's limit is written the same way, in `app.jadpo`:

```jadpo check project=rate-limits-on-an-api file=app.jadpo
application {
    apis: {
        main: {
            prefix: /
            rate_limit: {
                requests: 300
                within: 1m
            }
        }
    }
}
```

### What a client sees

A refused request gets a `429` with `Retry-After` and the standard
`RateLimit` headers, its wording from translations like any failure's
([Rate-limited requests](07-http.md#rate-limited-requests)). Every route
shows what it is limited to, in its OpenAPI entry (`x-jadpo-rate-limit`) and
in `jadpo routes`: its own limit, its API's or the default one. The routes
Jadpo answers itself show their own, a magic link's
sends and wrong codes among them, and each store's
[upload and download addresses](#uploading) show the default. A route test's
host counts nothing, so a route test never gets a 429 for these limits; a
limit is seen on `jadpo dev` and in a deployable. A magic link's send limits
are counted in the database, so a route test does see those.

### What a limit you write changes

A limit you write stands in for the default limits, so it can loosen them
as well as tighten them:

- A route's own limit has a count of its own. A request to that route
  counts against it and uses nothing of the caller's or address's default
  allowance.
- An API's limit is one count, which all the API's routes that write no
  limit of their own share, as the defaults are shared across every route.
- A request whose credential is refused still counts against its address's
  default allowance as well, whatever the route says, so a generous limit
  doesn't make guessing a credential any cheaper.
- Routes Jadpo answers itself, such as sign-in, webhooks, the OpenAPI
  document and health checks, keep their own limits. An API's limit doesn't
  reach them.

### Turning a limit off: `rate_limit: none`

A route that something else already limits, such as one only your own
services call through a gateway that counts them, may need no limit of
Jadpo's. `rate_limit: none` on the route, or on an API in `app.jadpo` for
its routes that write no limit of their own, turns the limits off:

```jadpo fragment
routes Restocks {
    prefix: /restocks

    /// Takes a batch of counts from the warehouse's own service.
    POST / {
        authentication: [AuthenticationMethod.service_key]
        rate_limit: none
        input: RestockBatch
        output: RestockReceived
        status: SuccessStatus.accepted
        run: take_restock(input)
    }
}
```

- **A person accepts it.** Turning a limit off lets a caller send as many
  requests as they like, so `jadpo check` fails until an acceptance lists
  it: `"main POST /restocks": PolicyChange.rate_limit_removed`, or `main:
  PolicyChange.rate_limit_removed` for an API
  ([Acceptances](18-records-and-manifest.md#acceptances)). The API record
  writes `rate_limit none` under the route, or under the API's own `api
  main` entry for an API, so the change is seen in review, and putting a
  limit back needs none. A new route or API that says it needs the
  acceptance too, since without it it would have the default limits; in a
  first commit, with nothing to compare, it is a notice
  ([What a first record holds](18-records-and-manifest.md#what-a-first-record-holds)).
- **What stays.** A request whose credential is refused still counts
  against its address's default allowance, so turning a limit off never
  makes guessing a credential cheaper. A route's own limit still stands in
  an API whose limits are off. The routes Jadpo answers itself, a route's
  `…/confirmation` among them, keep their own limits, and none of theirs
  can be turned off.
- **What it shows.** OpenAPI's `x-jadpo-rate-limit` is `"none"` in place
  of the limit, and `jadpo routes` says `none` (`"rate_limit": "none"`
  with `--json`).

`none` is the whole value: anything else that isn't a block is
[`route.rate_limit_invalid`](../errors/route.rate_limit_invalid.md).

### Who is counted: `by:`

`by:` says what a limit counts requests by:

- `RateLimitKey.caller`, the default, counts each signed-in caller
  separately, or each address when the caller isn't signed in.
- `RateLimitKey.ip` counts each address.

The address is the client's address as your app finds it
([Client addresses](10-configuration-and-time.md#client-addresses)). By
default that is the address the connection comes from. If your app runs
behind a proxy or load balancer of your own, you name the header that
proxy sets, so the limits count each client, not the balancer. An IPv4 client is counted by its
address. An IPv6 client is counted by its /64, the smallest block a
network hands one subscriber, so moving to another address in its own
block doesn't get it a fresh count.

The magic-link routes Jadpo generates
([Magic links](08-identity.md#magic-links)) are limited by address
without you writing anything.

### Where the counts are kept: `rate_limits: { store: }`

With no store named, each server counts in its own memory. A store shared
between servers is named with `rate_limits: { store: cache }` in
`app.jadpo`'s `application { }` block, and every server then counts in it, so
a client has one allowance however many servers its requests reach. Redis is
the store for that, natively and on Workers
([The Redis driver](#the-redis-driver)):

```jadpo check project=rate-limits-in-redis file=app.jadpo
application {
    connections: {
        cache: {
            driver: Driver.redis
            url: config.redis_url
        }
    }
    rate_limits: {
        store: cache
    }
}
```

```jadpo check project=rate-limits-in-redis file=config.jadpo
config {
    redis_url: RedisUrl
}
```

If the store can't be reached, each server counts in its own memory, so
limits stay roughly right and no request fails
([When it can't count](#when-it-cant-count)). Caches follow the same rule
([Caches](05-data.md#caches)).

The store must be a connection with `driver: Driver.redis` or
`driver: Driver.cloudflare_rate_limits`; anything else is a compile
error (`rate_limits.store_invalid`).

The same store also holds provider rate limits, a package's limits on
calls to its own API ([Calling](11-integrations.md#calling)). Your
servers then share one count of calls to a provider, rather than each
spending the whole allowance.

On Cloudflare Workers, a Worker's instances share no memory, so a
deployable built for Workers that serves an API must name a store, or
the compiler refuses it (`rate_limits.store_required`). The next section
shows the store Workers uses.

### Counting on Workers

An edge deployable built for Workers counts its rate limits in
Cloudflare's binding:

`app.jadpo`:

```jadpo check project=rate-limits-on-workers file=app.jadpo
application {
    connections: {
        limits: {
            driver: Driver.cloudflare_rate_limits
            namespace: 1001
        }
    }
    rate_limits: {
        store: limits
    }
    deployables: {
        edge: {
            serves: [main]
            target: Target.wasm
        }
    }
}
```

A connection with `driver: Driver.cloudflare_rate_limits` runs only on
Workers. Its `namespace:` is the first of the namespace ids in your
Cloudflare account that its bindings take. A binding counts one limit
over one window, so each limit your app counts there is a binding of its
own: `LIMITS_120_PER_60S` counts 120 a minute, and a route's `requests: 5`
`within: 1m` is `LIMITS_5_PER_60S`. Two routes with the same limit share a
binding and still count apart. The bindings are numbered from `namespace:`,
in order of window and then of requests, and `jadpo build` writes each into
the Wrangler file's `ratelimits`.

This store can count only windows of 10 or 60 seconds. A limit with any
other window, such as `within: 1h`, is a compile error
(`rate_limits.window_unsupported`), which names Redis as a store that can
count it. It is never counted over another window instead. A Redis store
counts any window on Workers too
([A Redis store on Workers](#a-redis-store-on-workers)).

A limit counted in the binding is approximate. Cloudflare keeps a count in
each of its locations and shares it only after a delay, so a client gets well
past the number you wrote before the first 429, and at small numbers, such as 10
a minute, a limit barely holds ([What the binding
promises](#what-the-binding-promises)). It guards against a flood of requests,
not an exact count. A Redis store keeps one count for every instance, but only
while it can be reached: when it can't, each instance counts in its own memory.
A counter in a Durable Object isn't built. So a limit that must hold exactly,
such as a number of free trials or of jobs waiting, is your app's own data:
count it in a record in your database, where a transaction keeps the count
exact.

The binding says only whether a request is within the limit, so a
refused client is told to try again after the window's whole length. If
the Worker hasn't got a binding, or the binding throws or doesn't answer
within 500 ms, the instance counts in its own memory instead. That is
logged once for each instance, and no request fails for it.

[Rate limits on Workers](#rate-limits-on-workers) has the details.

### What a limit doesn't promise

A limit is per caller or per address. It doesn't cap what everyone does
between them: `by:` has no value that counts all callers together, so a
client with many addresses gets the allowance many times. A limit makes an
expensive anonymous route more costly to abuse, but it isn't a budget. A
route that starts expensive work, or calls a model and spends money each
time, needs a cap of its own as well: a limit on the work waiting, kept in
your data, or for a model the AI budget's `over_budget`
([Budgets](21-ai.md#budgets)).

What else falls short depends on where the counts are kept:

- **In memory, the native host's default.** Each server has its own counts,
  so several servers each give the whole allowance. A restart starts every
  count again, so a long window is only as good as the server's uptime. When
  the 16 MB allowance runs out, the counters whose windows end soonest are
  dropped first, so enough different addresses can win some of them a fresh
  count.
- **In Cloudflare's binding, on Workers.** Counts are per Cloudflare location
  and rough: a limit of 5 let 24 through when measured
  ([What the binding promises](#what-the-binding-promises)).
- **In Redis.** One count and one window for every server and instance, timed
  by Redis's own clock. While Redis can't be reached, each counts in its own
  memory, as above. A count Redis loses, to a restart that keeps no data or to
  eviction when its memory is full, starts again.

## Cache drivers and what a cache may hold
<!-- topic: caches-drivers-and-what-they-hold -->

A cache lives in a Redis-compatible service and holds only what is harmless to
lose. [Caches](05-data.md#caches) says how you add one and how its copies stay
current. This topic says which services can hold a cache and what a cache may
hold.

### Redis-compatible services

Upstash, Valkey, Amazon ElastiCache and Redis itself all use the Redis
driver, on the native target and on Workers. Each service's settings are
listed on the driver's page, as every driver's are
([The Redis driver](#the-redis-driver)).

### `Driver.memory`

`Driver.memory` keeps a cache in each server's own memory. Each server
then has its own cache, emptied on every restart, and a change one server
clears is still served by the others until their entries reach their
`keep:`. You may use it in production on one server: `jadpo check`
reports it as `connection.memory_cache` until you decline it with a
reason. It takes no setting. On Workers it is a compile error
(`deployable.target_unsupported`), because a Worker keeps no memory
between requests.

### Cloudflare KV

Cloudflare KV isn't a cache driver. A change to KV can take a minute to
reach every location, so an entry you invalidated could still be served.
An app that wants KV calls it as a package.

### What a cache may hold

A cache holds only what is harmless to lose: cached records and query
results, route rate limits, and provider rate limits shared across
servers. All of them go through the same `rate_limits: { store: cache }`
and caching settings.

A cache never holds idempotency keys, webhook de-duplication, sessions,
OAuth grants, poll state, schedule leases, batch positions, the records
of a multi-step call or the outbox. Each of those must survive a
restart, so each lives in a database. Naming a cache-only store for one
of them is a compile error naming the feature.

## Files
<!-- topic: files -->

[Export records to a file](../guides/18-export-records-to-a-file.md) writes a file your app makes, start to finish.

To keep a file, such as a price sheet a supplier sends, give an entity a
field of type `File`. The record holds the file's key, name, size and
type, and the bytes live in a store of files. A store is a connection that
provides the `files` capability: the built-in [disk driver](#the-disk-driver)
on the native target, or the [S3 driver](#the-s3-driver) on any target.

A bakery keeps its price sheets in a folder on its server. `app.jadpo`
names the store:

```jadpo check project=files-put file=app.jadpo
application {
    connections: {
        sheets: {
            driver: Driver.disk
            path: "/var/lib/bakery/sheets"
        }
    }
}
```

`sheets` is your name for the connection, and `Driver.disk` and its `path:` are
built in.

`domains/bakery/entities/price_sheet.jadpo` keeps a file in that store. `File`
and `FileType` are built in:

```jadpo check project=files-put file=domains/bakery/entities/price_sheet.jadpo
/// A supplier's price sheet, kept as it was sent.
entity PriceSheet {
    id: Uuid
    supplier: Text {
        min_length: 1
        max_length: 80
    }
    sheet: File {
        store: sheets
        max_size: 5mb
        types: [FileType.csv]
    }

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
    }
}
```

The field's settings:

- `store:` names the connection, as it does for entities and caches. Two
  folders are two connections.
- `max_size:` is the largest file the field accepts. You must write it.
- `types:` lists the file types it accepts. Leave it out and any type goes.

A file is kept in the field only when it fits all three, which every
write checks ([What a write checks](#what-a-write-checks)).

### Writing a file your app makes: `put`

Your app writes a file with `attempt sheets.put(bytes, FileType.csv)`,
which returns a `File` to store in a field. `put` is an outside call, so you make it before the
action's writes, while no transaction is open
([Outside calls hold no transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).
In an action with several changing calls it is a keyed step, like a
provider call, and its key is derived as any step's is, so a rerun writes
the same object again
([Several changing calls in one action](12-jobs-and-events.md#several-changing-calls-in-one-action)).
Bytes that are never attached to a record are deleted after a day.

Here `sheets.put` keeps the bytes before the action reads or writes
anything, and gives the `File` that the record keeps. An action's parameter is
always a named type, so `SheetText` is one of your app's.

`domains/bakery/types/sheet_text.jadpo`:

```jadpo check project=files-put file=domains/bakery/types/sheet_text.jadpo
/// A price sheet as a supplier sends it.
type SheetText = Text {
    min_length: 1
    max_length: 100000
}
```

A store with no room answers `storage_full`, which only a failure of kind
`unavailable` can map, and the action has to say which of your failures that is.

`domains/bakery/failures/sheet_not_kept.jadpo`:

```jadpo check project=files-put file=domains/bakery/failures/sheet_not_kept.jadpo
/// The sheets store had no room for a sheet.
type SheetNotKept = Failure {
    kind: FailureKind.unavailable
    message: "There was no room to keep the sheet."
}
```

`domains/bakery/actions/keep_prices.jadpo`. Its `use` lines import from
your app's other files, `use app { sheets }` the connection in `app.jadpo`:

```jadpo check project=files-put file=domains/bakery/actions/keep_prices.jadpo migrate=initial
use app { sheets }
use bakery/entities { PriceSheet }
use bakery/types { SheetText }
use bakery/failures { SheetNotKept }

/// Keeps a price sheet as it was sent.
action keep_prices(
    supplier: PriceSheet.supplier,
    sheet_text: SheetText
) fails SheetNotKept -> PriceSheet {
    var sheet: File = attempt sheets.put(encoding.to_utf8(sheet_text), FileType.csv) {
        storage_full: SheetNotKept
    }
    return PriceSheet.create {
        set: {
            supplier: supplier
            sheet: sheet
        }
    }
}
```

A test runs it against an in-memory store, so nothing touches the disk.

`domains/bakery/actions/keep_prices.test.jadpo`:

```jadpo check project=files-put file=domains/bakery/actions/keep_prices.test.jadpo
use bakery/entities { PriceSheet }

test "a supplier's sheet is kept on its record" {
    var price_sheet: PriceSheet = attempt keep_prices("Millers", "flour,1.20\nrye,2.40\n")
    assert price_sheet.supplier == "Millers"
}
```

### Reading a file: `read`, and formats

A store moves bytes in and out and knows nothing of what is inside.
Formats (CSV, TSV, JSON, JSON Lines) turn bytes into your app's types and
back, whatever store the bytes came from. Your code joins the two:

- `store.read(file)` returns the file's contents as
  `FileContents` ([Other built-in types](02-values-and-types.md#other-built-in-types)),
  for passing the bytes on to a provider
  ([`store.read(file)`](#storereadfile)). The format helpers don't accept it. It reads
  the whole file into memory, so it is capped: reading a field whose
  `max_size` is over the whole-read limit of 10 MB is a compile error
  pointing at the format helpers or `batches.each`.
- Rows in a file, of any size, are read and written only through the
  batch helpers: `csv.read`, `csv.write`, `tsv`, `json_lines`,
  `json.read` and `json.write`
  ([Batches](12-jobs-and-events.md#batches)).
  [Data formats](19-standard-library.md#data-formats-json-csv-tsv-and-json-lines)
  lists their operations. There is no loop over a file's rows, and no
  parse of a whole file into a list. A provider's CSV report is put in a
  store and read the same way.
- `json.read(text, as:)` is only for single JSON documents in memory,
  such as request bodies and provider answers.

Media services, such as Cloudinary and Uploadcare, are ordinary packages.
You call them through their own operations and pure functions, such as
one that builds a transformation URL, because they can't do the whole
`files` job.

### Files in development and tests

`jadpo dev` keeps every store's files in a folder under `.jadpo/files/`,
whatever the store's driver, so nothing leaves your machine. A test keeps
them in memory
([The disk driver in `jadpo dev`](#the-disk-driver-in-jadpo-dev)).

### Deleting and erasing

Deleting the record, or clearing the field, deletes the bytes after the
change commits, through a generated subscriber, because an action writes
only one store ([One store per action](06-reads-and-writes.md#one-store-per-action)).
A `File` field can be marked `personal:`. Erasure and retention then
reach it like any field ([Personal data](15-personal-data.md)).

Bytes go only once no record holds them, and never before the change
that let go of them has committed:

- **What counts.** Deleting a record, a cascade included, clearing its
  `File` field or setting it to another file lets go of the file it held;
  so does taking a `File` out of a structured field, a `List<File>` or an
  object's, however deep. A `File` copied into a second record is held
  twice, and its bytes stay until both let go. A lifecycle's `delete`
  that only hides the record still holds the file.
- **When.** The commit that leaves a file held by no record also keeps
  an event in the outbox, and its delivery deletes the bytes, retried
  like any delivery. A crash after the commit leaves the event for the
  tick's sweep, so the bytes still go. A change that leaves no event,
  such as a purge, is found by the tick within a minute.
- **Bytes a put kept.** A `put` records its file as held by none before
  its bytes are sent. Bytes no record holds a day later, such as those of
  an action that failed after its `put`, are deleted by the tick.
- **Never held again.** Once its bytes are being deleted, a `File` can't
  be kept in a record: a write that tries stops with a fault, keeping
  nothing.
- **A column or table dropped.** A retired `File` column's rows, and a
  retired table's, still hold their files. A migration that drops the
  column or table lets go of each in the same transaction, and the tick
  deletes the bytes no record holds any more, as long as a `File` field
  still names their store of files
  ([Removing data](05-data.md#removing-data)).
- **Several databases.** The holders are counted in the database whose
  records hold the files. When fields in entities of two databases name
  one store of files, each database counts its own records, and the bytes
  go only once neither holds the file. The database whose records let go
  marks the file in every other first, and while it does, a write there
  that would keep the file stops with a fault, as it does once the bytes
  are being deleted; if another's records still hold it, every mark is
  taken back and the bytes stay until those let go too. A `put` records
  its file as held by none in the database of the first entity, by name,
  whose field names the store.

### The disk driver

`Driver.disk` keeps files on the server's own disk. It works in
production on the native target only, and on Workers it is a compile
error. The build manifest records that the app then runs on one server,
since a second server wouldn't see the files: each deployable that
reaches a disk store lists those stores as its `one_server`
([The manifest](18-records-and-manifest.md#the-manifest)).

`app.jadpo`:

```jadpo check project=files-disk-driver file=app.jadpo
application {
    connections: {
        uploads: {
            driver: Driver.disk
            path: "/var/lib/acme/uploads"
            free_space_floor: 5%
        }
    }
}
```

- **Where.** `path:` is the folder the store's files are kept in,
  written in full with no `.` or `..` in it, and never inside the
  project's own folder, where git, `jadpo build` and `jadpo dev` would
  reach them: `jadpo check` refuses any other
  ([`connection.disk_path_invalid`](../errors/connection.disk_path_invalid.md)),
  following a link that leads into the project. As a deployable starts it
  makes the folder, readable by the app's user only, when it is missing,
  and doesn't build a store whose folder other users can write to,
  listing it in `runtime.started`'s `unbuilt`, since they could plant
  files it reads; so is a store with no `path:`, answering
  `misconfigured` when used.
- **The erasure log.** A store named by `privacy: { erasure_log: }` keeps a
  file for each person erased, under `erasure-log/` in its folder, which no
  file's key can name and nothing deletes
  ([What erasure doesn't rewrite](15-personal-data.md#what-erasure-doesnt-rewrite)).
- **Exports.** A store named by `privacy: { exports: }` keeps a person's
  encrypted export under `privacy-exports/`, which no file's key can name,
  until its link is used or ends
  ([Exports](15-personal-data.md#exports)).
- **Files never change.** Each is kept under a key the runtime
  generates, a UUID sharded into two directory levels, never one derived
  from a file's name. The driver refuses any key that doesn't match its
  own pattern, opens each folder and file relative to the one above it
  without following symbolic links, reads only a regular file, and
  writes folders and files readable by the app's user only.
- **Space.** A write that runs out of space fails as `storage_full`.
  `free_space_floor:`, a percentage from `0%` up to, but not, `100%`, 5%
  by default, is the share of the disk kept free: a put, an upload or a
  join that would leave less free than it answers `storage_full` and
  writes nothing, so imports and the database aren't starved of space.
  The floor is a [monitoring threshold](#thresholds-across-requests).
- **Commands.** `jadpo files ls`, `show`, `get`, `put` and `copy` reach
  the store's folder on the server, or `jadpo dev`'s copy with `--dev`.
  `jadpo files copy /var/lib/acme/uploads uploads` copies its files and
  its erasure log into another store, which is how you move off one
  server ([`jadpo files`](14-tooling.md#jadpo-files)).

A deployable built for Workers that uses `Driver.disk` is refused
([`deployable.target_unsupported`](../errors/deployable.target_unsupported.md)).
`jadpo dev`'s disk driver answers a full disk with `storage_full`.

### The S3 driver

`driver: Driver.s3` keeps files in a bucket on any S3-compatible service,
on the native target and on Workers. `app.jadpo` names the bucket and where
its credential comes from:

```jadpo check project=files-s3 file=app.jadpo
application {
    connections: {
        uploads: {
            driver: Driver.s3
            host: config.uploads_host
            region: "auto"
            bucket: "acme-uploads"
            credential: {
                key_id: config.uploads_key_id
                secret: config.uploads_secret
            }
        }
    }
}
```

`config.jadpo` declares the settings, the secret one `secret: true`, read from
each deployment's environment and never seen by code or written to a log:

```jadpo check project=files-s3 file=config.jadpo
config {
    uploads_host: Url
    uploads_key_id: Text
    uploads_secret: Text {
        secret: true
    }
}
```

A wrong or missing setting is
[`connection.key_missing`](../errors/connection.key_missing.md),
[`connection.key_invalid`](../errors/connection.key_invalid.md) or
[`connection.value_invalid`](../errors/connection.value_invalid.md).

`host:` is the service's whole address, with `https://` and nothing after its
name; `http://` only for this machine. `region:` and `bucket:` are text
written out or a setting. There are no presets: each service is the driver
with its own settings.

| Service | `host:` | `region:` |
|---|---|---|
| Cloudflare R2 | `https://<account>.r2.cloudflarestorage.com` | `auto` |
| Amazon S3 | `https://s3.<region>.amazonaws.com` | the bucket's region |
| Backblaze B2 | `https://s3.<region>.backblazeb2.com` | the bucket's region |
| DigitalOcean Spaces | `https://<region>.digitaloceanspaces.com` | the region, `nyc3` |
| MinIO | `http://localhost:9000`, or its `https://` address | `us-east-1`, unless it was set up otherwise |

Requests are signed with AWS Signature Version 4. `put`, `read` and an
export's pieces go from your app to the service, signed there. Downloads and
uploads don't pass through your app at all: a download link is a presigned
`GET` to the service, and an upload slot's address is a presigned `PUT`, so
the file goes from the client to the bucket. The bucket's CORS settings must
let a browser client do that.

- **Signed addresses are the service's.** What refuses one, an expired or
  altered address among them, is the service's own answer, not Jadpo's, and a
  download's headers are the ones the link asks the service to send.
- **What's checked at the attach.** A presigned address can't count bytes or
  read them as they go, so a body over `max_size:`, one of a type its field
  doesn't take and one sent compressed all reach the bucket and are refused
  at the attach, `422` `invalid_value`, nothing kept in the record. The bytes
  are never promoted to the file's key, and are swept after a day as any
  never-attached upload is.
- **Files never change.** A whole upload waits under its slot and is copied
  into the file's key by the attach, so a slot's address, still good until its
  15 minutes are up, can't change a file already attached.
- **Files in parts.** A slot in parts is the same on this driver as on the disk:
  each part goes to `PUT /files/<store>/uploads/<token>/parts/<n>`. Here that
  address answers `307` with the presigned `UploadPart` the part's bytes go to,
  so the client needs nothing but to follow it and resend; a client's first
  part's `Content-Disposition` and `Content-Type` are read at the redirect, since
  a part sent straight to the bucket can't say them.
- **Hashes.** A file a client uploads has no hash of its own on this driver,
  since nothing reads its bytes on the way in; the service's own `ETag` serves a
  download's ranges and `If-Range`.
- **Exports.** An export's pieces are joined into one file by reading each
  and sending it on as equal parts, which every S3-compatible service accepts;
  a Worker reads the pieces through its subrequests, so a Worker holding very
  many pieces of a very large export can run out of them.

Moving between stores, and off one server, is what `jadpo files copy` does
([`jadpo files`](14-tooling.md#jadpo-files)).

### Downloading

An `Output` that picks a `File` field sends a signed link valid for five
minutes, with the file's name, size and type. The read has already passed
policy, field restrictions included, so there is no separate download
operation to protect. A `File` in a failure's `client:` field goes out the
same way.

The link goes out as an object. `url` is relative, since your app's own
origin serves it:

```json
{ "url": "/files/sheets/eyJrIjoi…", "name": null, "size": 1234, "type": "text/csv" }
```

`name` is `null` for a file `store.put` made, which has no name of its own. A
person's [export](15-personal-data.md#export) holds the same object for each
`File` field it reaches.

The link is `GET /files/<store>/<link>`: `<link>` is a signed value naming
the file, what it holds and when the link expires, so answering one reads no
record. A link names one file in one store: it is good for nothing else,
and an altered or expired link is `403`, `link_invalid` or `link_expired`.
It holds the file's name, so don't put it where a name shouldn't be seen,
and a client should ask for a new one rather than keep it. A file whose
bytes have gone answers `404` `file_not_found`. These answers count against
the default rate limits as any request does.

A route that repeats its answer for an `Idempotency-Key` repeats the link it
first gave, which may have expired by then.

On the disk driver your app serves downloads from its own origin. It
answers single-range `Range` requests and `If-Range`, with an ETag from the
file's hash, and reads in fixed sizes, so a 2 GB download uses the memory a
2 KB one does. A `Range` that isn't one well-formed range of bytes, a list
of several among them, is read as no `Range` at all, so the whole file comes
once. A well-formed range past the end of the file is `416`. A file kept
before files were hashed has no ETag, and a `Range` with `If-Range` is then
answered whole. Because the origin is your app's own, every download is sent
with `Content-Disposition: attachment` (except for `png`, `jpeg` and `webp`
images, which are `inline`), `X-Content-Type-Options: nosniff` and
`Content-Security-Policy: sandbox`. The client's file name only ever goes in
`filename*` (RFC 6266), and a file with no name is saved as `download.` and
its type's extension.

The key that signs a store's links is the store's own: 32 random bytes in
`link-key` in its folder, made the first time a link is needed, the app's
user's alone, which no file's key can name. Following a link makes none.
Deleting it ends every link the store has given, and the next link makes
another.

### Not built yet

The rest of this topic is the design for what comes next, and none of it
works today.

#### Image variants and scanning

Both come when an app needs them.

- **Image variants**, such as a thumbnail, are declared on a `File`
  field, `variants: { thumb: 200x200 }`, and made by the runtime over any
  store, so no store needs to offer them and the `files` job stays the
  same everywhere. The runtime checks an image's pixel dimensions before
  decoding it. A variant is read as `user.avatar.variants.thumb`, a
  `File` that becomes a signed link in an `Output` like the original.
- **Virus scanning** is the `scanning` capability, named in
  `application { }` as `scanning: { connection: clamav }`. A ClamAV
  container package fills it ([Services](11-integrations.md#services)),
  or a scanning API's package. With it set, Jadpo scans every upload
  itself. A file stays in a scanning state, and can't be attached, until
  it passes. An infected file is refused like one of the wrong type, and
  deleted.

## Uploading
<!-- topic: uploading -->

Files go straight from the client to the store, not through your app's
routes, so the 1 MB limit on a request body
([What is refused](07-http.md#what-is-refused)) isn't in the way:

1. An action calls the generated `PriceSheet.sheet_upload()`, one for each
   `File` field of the entity, which returns an `UploadSlot`.
2. The client sends the file to the slot's address, `PUT` to its `url`.
3. The client sends the slot's `token` in an ordinary create or update, in
   an `Input` field of type `FileUpload`. A write takes a `FileUpload` for a
   `File` field in `set:` or `patch:`, as it takes a `File`.

`domains/bakery/entities/price_sheet.jadpo` keeps a sheet a supplier sends:

```jadpo check project=files-upload file=app.jadpo hidden
application {
    connections: {
        sheets: {
            driver: Driver.disk
            path: "/var/lib/bakery/sheets"
        }
    }
}
```

```jadpo check project=files-upload file=domains/bakery/entities/price_sheet.jadpo
/// A supplier's price sheet, kept as it was sent.
entity PriceSheet {
    id: Uuid
    sheet: File {
        store: sheets
        max_size: 5mb
        types: [FileType.csv]
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

`domains/bakery/types/sheet_upload.jadpo` is what the client sends once the
file has gone:

```jadpo check project=files-upload file=domains/bakery/types/sheet_upload.jadpo
/// The sheet a supplier has uploaded.
type SheetUpload = Input {
    sheet: FileUpload
}
```

`domains/bakery/types/sheet_view.jadpo`:

```jadpo check project=files-upload file=domains/bakery/types/sheet_view.jadpo
use bakery/entities { PriceSheet }

/// A kept sheet and the link to its file.
type SheetView = Output {
    pick: [PriceSheet.id, PriceSheet.sheet]
}
```

`domains/bakery/actions/sheet_slot.jadpo` and
`domains/bakery/actions/keep_sheet.jadpo`:

```jadpo check project=files-upload file=domains/bakery/actions/sheet_slot.jadpo
use bakery/entities { PriceSheet }

/// Where a supplier sends their sheet.
action sheet_slot() -> UploadSlot {
    return PriceSheet.sheet_upload()
}
```

```jadpo check project=files-upload file=domains/bakery/actions/keep_sheet.jadpo migrate=initial
use bakery/entities { PriceSheet }
use bakery/types { SheetUpload, SheetView }

/// Keeps the sheet a supplier has uploaded.
action keep_sheet(input: SheetUpload) -> SheetView {
    var saved_sheet: PriceSheet = PriceSheet.create {
        set: {
            sheet: input.sheet
        }
    }
    return SheetView {
        id: saved_sheet.id
        sheet: saved_sheet.sheet
    }
}
```

`domains/bakery/routes/sheets.jadpo`:

```jadpo check project=files-upload file=domains/bakery/routes/sheets.jadpo
use bakery/types { SheetUpload, SheetView }
use bakery/actions { keep_sheet, sheet_slot }

routes Sheets {
    prefix: /sheets

    POST /slot {
        authentication: RouteAuthentication.none
        output: UploadSlot
        run: sheet_slot()
    }

    POST / {
        authentication: RouteAuthentication.none
        input: SheetUpload
        output: SheetView
        status: SuccessStatus.created
        run: keep_sheet(input)
    }
}
```

The slot is an object: `url` is relative, since your app's own origin takes
the file, `token` is what the client sends back, and `max_size` the most
bytes the address accepts:

```json
{ "url": "/files/sheets/uploads/upl_eyJrIjoi…", "token": "upl_eyJrIjoi…", "max_size": 5000000 }
```

A slot's address is good for 15 minutes from when it was given, and for one
file, whose bytes then never change. The token is good for as long as the
bytes are there, so a slow client can attach after the address has expired.
Uploads that are never attached are deleted after a day
([Deleting and erasing](#deleting-and-erasing)).

Asking for a slot needs the `create` or `update` grant on the entity
([Asking for an upload slot](09-policy.md#asking-for-an-upload-slot)). A
slot is signed for its store, so asking for one asks nothing of it.

Sending the file:

- The address is `PUT /files/<store>/uploads/<token>`, or, on the S3 driver, the
  presigned address the slot's `url` gives ([The S3 driver](#the-s3-driver)); for
  a field over 100 MB, see [Large uploads go in parts](#large-uploads-go-in-parts). It answers
  `204` once the file is kept. These answers count against the default rate limits
  as any request does.
- `Content-Type` may say the file's type, and `Content-Disposition` its name
  (`filename*=UTF-8''…`, RFC 8187), which is the name its signed link and
  download give it. The type is only ever a hint: a file's type comes from its
  first bytes. Text that has no magic number of its own takes the type its
  field lists when there is only one, or the type `Content-Type` claims, among
  the text types its first bytes could be.

| What the address refuses | Answer |
|---|---|
| An altered address, or one past its 15 minutes | `403`, `link_invalid` or `link_expired` |
| A body over `max_size:`, at its first byte over | `413` `file_too_large` |
| A body whose first bytes aren't a type its field takes | `415` `file_type_refused` |
| A `Content-Encoding` ([Compressed uploads](#compressed-uploads)) | `415` `content_encoding_refused` |
| A second file to the same slot | `409` `upload_already_sent` |
| A disk that would be left below `free_space_floor:` | `503` `storage_full` |

On the disk driver the file is streamed to a temporary file as it arrives,
counted, hashed and type-checked, then synced and linked into place, and the
directory is synced, so a client that stops part-way leaves nothing and a
crash leaves the whole file or none of it.

Attaching it. Before the write's statement runs, the runtime checks the
`FileUpload`: that the token is one the field's store signed for that field
and no other, that the file is there, its size, and its type from its first
bytes rather than what the client claimed. A mismatch is `invalid_value`,
`422`, and nothing is written. What fits is then held to the field's settings
as any `File` is ([What a write checks](#what-a-write-checks)). Asking the
store is an outside call, so a write that attaches an upload comes before the
action's first write, as any outside call does
([`data.write_before_call`](../errors/data.write_before_call.md)), and the
reads before it are a snapshot ([Outside calls hold no
transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).

### Large uploads go in parts

A field whose `max_size` is over 100 MB gets a slot in parts instead of a
single address: the same `UploadSlot`, on every store, holding `part_size`,
the size of each part, and `parts_url`, the address its parts go to, in place
of `url`. A slot in parts is good for six hours from when it was given rather
than 15 minutes, so a large file on a slow connection can finish:

```json
{ "token": "upl_eyJrIjoi…", "max_size": 200000000, "part_size": 16777216, "parts_url": "/files/sheets/uploads/upl_eyJrIjoi…/parts" }
```

The client splits the file into parts of exactly `part_size` bytes, the last
one no larger, and sends each to
`PUT /files/<store>/uploads/<token>/parts/<n>`, numbered from 1, in any order
and as many at once as it likes. A part is 16 MiB, unless the field is so
large that it would then take more than 10,000 parts, when `part_size` is the
whole number of MiB that keeps it within them. A part the connection dropped
on leaves nothing, and any part may be sent again, the last one to finish
standing:

```text
POST /imports/slot                          an app route calling CustomerImport.sheet_upload()
<- 200 { "token": "upl_…", "max_size": 200000000, "part_size": 16777216, "parts_url": "/files/sheets/uploads/upl_…/parts" }
PUT /files/sheets/uploads/upl_…/parts/1     16 MiB
<- 204
PUT /files/sheets/uploads/upl_…/parts/2     the connection drops; the client resends part 2
<- 204
POST /imports { "sheet": "upl_…" }          the ordinary create joins the parts, checks size and type
<- 201
```

The file's name and the type it claims are read from the first part's
`Content-Disposition` and `Content-Type`, and the first part's bytes are the
ones its type is told from. The token is attached as for any upload.

| What a part's address refuses | Answer |
|---|---|
| An altered address, one past its six hours, or a part number that isn't a whole number from 1 | `403`, `link_invalid` or `link_expired` |
| A slot's own address sent parts, or a plain slot's sent part numbers | `403` `link_invalid` |
| A part over `part_size`, or over what is left of `max_size`, or numbered past the last a field of `max_size` can have | `413` `file_too_large` |
| A first part whose first bytes aren't a type its field takes | `415` `file_type_refused` |
| A `Content-Encoding` | `415` `content_encoding_refused` |
| A part sent once its file is joined | `409` `upload_already_sent` |
| A disk that would be left below `free_space_floor:` | `503` `storage_full` |

Attaching the `FileUpload` joins the parts, then checks the whole file as any
upload is checked. A part that hasn't been sent is `invalid_value`, `422`, and
so are parts that aren't equal: every part but the last must be exactly
`part_size`, and the last no larger and not empty. The parts are kept, so the
client can send what is missing and attach again. Joining them on a disk that
has no room is `503` `storage_full`.

On the disk driver each part goes to a temporary file as it arrives and is
renamed into place once whole, so a resend replaces it atomically. The parts
are joined in order into one file, which is linked into place, and removed.
Parts of an upload never attached are deleted with it after a day ([Deleting
and erasing](#deleting-and-erasing)).

### Compressed uploads

An upload sent with a `Content-Encoding` is refused, `415`
`content_encoding_refused`, before any of it is read. A gzip file, such as
`.csv.gz`, is read only by a batch helper given `max_unpacked_size:`, and
going past that size fails the file, so a small upload can't unpack to
gigabytes. That reading is built ([Reading gzip](#reading-gzip)). Jadpo
unpacks no other compression and no archives, such as zip.

## Audit trail
<!-- topic: audit-trail -->

[Keep a record of who changed what](../guides/16-keep-a-record-of-who-changed-what.md) does the whole job, start to finish.

An entity keeps no history of its changes unless you ask. Give it an
`audit:` section and it keeps a history of every change: who made it,
when, through which action and request, and each changed field's value
before and after. `retention:` says how long each entry is kept. Here it is
seven years, from a setting of your app.

`config.jadpo`:

```jadpo check project=audit-first file=config.jadpo
config {
    audit_retention: Duration {
        default: 2557d
    }
}
```

```jadpo check project=audit-first file=app.jadpo hidden
application {}
```

`domains/billing/entities/invoice.jadpo`:

```jadpo check project=audit-first file=domains/billing/entities/invoice.jadpo
/// A bill, whose every change is kept for seven years.
entity Invoice {
    id: Uuid
    number: InvoiceNumber

    audit: {
        retention: {
            after: config.audit_retention
        }
    }
}
```

`InvoiceNumber` is a standard type built into Jadpo, as `audit:` is. `Invoice`
is your app's, and so is the action that issues one.

`domains/billing/actions/issue_invoice.jadpo`:

```jadpo check project=audit-first file=domains/billing/actions/issue_invoice.jadpo
use billing/entities { Invoice }

/// Issues an invoice.
action issue_invoice(number: InvoiceNumber) -> Invoice {
    return Invoice.create {
        set: {
            number: number
        }
    }
}
```

Nothing else is needed: the action writes no entry itself. This test reads the
entry back, with the `history` query Jadpo generates for the entity.

`domains/billing/actions/issue_invoice.test.jadpo`:

```jadpo check project=audit-first file=domains/billing/actions/issue_invoice.test.jadpo migrate=initial
use billing/entities { Invoice }

test "issuing an invoice leaves an entry in its history" {
    var invoice: Invoice = issue_invoice("INV-1")
    var page: Page<AuditEntry> = Invoice.history(invoice.id)
    assert list.map(page.items, entry -> entry.change) == [AuditChange.created]
}
```

- Each entry is written in the same transaction as the change, in the
  same store, so a change can't happen without its entry, a change a
  delete's cascade makes included. Entries are only ever added: nothing in
  your code changes or removes one.
- "Who" is the principal, the signed-in caller. For schedules and
  subscribers it is the application, together with the trace of the
  request that emitted the event, so a change made later is traced back
  to the click that caused it.
- Each changed field's value is kept as its canonical text, as
  `text.from` gives it (`GBP 120.00`, `2026-10-25`, an enum's variant by
  name), or as its JSON for a type with no single text form. A field no
  request may touch, `FieldAccess.server_only`, is left out.
- `retention:` is a `Duration` setting, as every period is
  ([Where the periods come from](15-personal-data.md#where-the-periods-come-from)),
  counted from when each entry was written, so it names no `since:`.
  `audit: {}` keeps each entry until its record is erased.

### Reading a history: `history`

`Invoice.history(invoice_id)` is a generated query giving the record's
history newest first, one page of 25 entries at a time. Its `next` is
the cursor for the page after, which you pass back as `after:`.

What a caller gets depends on what they may read. Here each invoice belongs to
the clerk who issued it, and only that clerk may read its `discount`. `principal`
and `authentication` in `app.jadpo` say who signs in
([Sign-in and identity](08-identity.md)); the rest is the app's own, with
`audit_retention` as above.

`app.jadpo`:

```jadpo check project=audit file=app.jadpo
use billing/entities { Clerk }

application {}

principal {
    user: {
        subject: Clerk.handle
    }
}

authentication {
    api_token: {}
}
```

```jadpo check project=audit file=config.jadpo hidden
config {
    audit_retention: Duration {
        default: 2557d
    }
}
```

```jadpo check project=audit file=domains/billing/types/handle.jadpo hidden
/// A clerk's handle.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=audit file=domains/billing/types/invoice_note.jadpo hidden
/// A line of text about an invoice.
type InvoiceNote = Text {
    max_length: 200
}
```

```jadpo check project=audit file=domains/billing/failures/handle_taken.jadpo hidden
/// Someone has that handle already.
type HandleTaken = Failure {
    kind: FailureKind.conflict
}
```

`domains/billing/entities/clerk.jadpo`, with `Handle` a short `Text` of the
app's:

```jadpo check project=audit file=domains/billing/entities/clerk.jadpo
use billing/types { Handle }

/// Someone who keeps the books.
entity Clerk {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

`domains/billing/entities/invoice.jadpo`, with `clerk_id`, `note` and `discount`
new, and `InvoiceNote` another short `Text`:

```jadpo check project=audit file=domains/billing/entities/invoice.jadpo migrate=initial
use billing/entities { Clerk }
use billing/types { InvoiceNote }

/// A bill, whose every change is kept for seven years.
entity Invoice {
    id: Uuid
    clerk_id: Clerk.id {
        on_delete: OnDelete.restricted
    }
    number: InvoiceNumber
    note: InvoiceNote?
    discount: Int {
        policy: {
            read: [clerk_id]
            update: [clerk_id]
        }
    }

    policy: {
        create: [clerk_id]
        read: [Access.authenticated]
        update: [clerk_id]
    }

    audit: {
        retention: {
            after: config.audit_retention
        }
    }
}
```

`domains/billing/actions/invoice_changes.jadpo`:

```jadpo check project=audit file=domains/billing/actions/invoice_changes.jadpo
use billing/entities { Invoice }

/// The invoice's changes, newest first, as the caller may see them.
action invoice_changes(
    me: Principal.user,
    invoice_id: Invoice.id,
    after: PageCursor?
) -> Page<AuditEntry> {
    return Invoice.history(invoice_id, after: after)
}
```

It needs the `read` grant on the record, and leaves out the fields the
caller can't read. Here anyone signed in may read an invoice but only
its clerk its `discount`, so another clerk sees each change without it.
A caller who may not read the record, and anyone once the record has
been deleted, gets an empty page; a test's call without a caller reads
every entry its `id` has.

Each entry is an `AuditEntry`:

| Field | Holds |
|---|---|
| `at` | When the change was made, the operation's `clock.now` |
| `change` | `AuditChange.created`, `.updated` or `.deleted`. A lifecycle's `delete` transition keeps the record, so it is `.updated` |
| `by` | `AuditBy.user`, `.service`, `.application` (a schedule or a subscriber) or `.no_caller` (a test's, a seed's or a tool's call without a caller) |
| `user_id`, `service_id` | The signed-in user's or service's `id`, or `none` |
| `action` | The outermost action the change was made through, by name |
| `request` | The request's id, when a request made the change |
| `trace` | The W3C trace id it was made in, which a subscriber keeps from the request that emitted its event |
| `cause_entity`, `cause_id` | For a change a delete's cascade made, the entity, by name, and the `id` of the record whose delete made it; `none` for a change made directly ([Changes a delete's cascade makes](#changes-a-deletes-cascade-makes)) |
| `fields` | Each changed field, an `AuditFieldChange`: its name, `field`, and its text `before` and `after`, `none` where it had no value |

This test issues an invoice, notes a payment, and reads both changes
back, through three ordinary actions of this app.

`domains/billing/actions/hire_clerk.jadpo`:

```jadpo check project=audit file=domains/billing/actions/hire_clerk.jadpo
use billing/entities { Clerk }
use billing/types { Handle }
use billing/failures { HandleTaken }

/// Takes on a clerk.
action hire_clerk(handle: Handle) fails HandleTaken -> Clerk {
    return attempt Clerk.create {
        set: {
            handle: handle
        }
        conflict: {
            Clerk.handle: HandleTaken
        }
    }
}
```

`domains/billing/actions/issue_invoice.jadpo`:

```jadpo check project=audit file=domains/billing/actions/issue_invoice.jadpo
use billing/entities { Invoice }

/// Issues an invoice.
action issue_invoice(me: Principal.user, number: InvoiceNumber) -> Invoice {
    return Invoice.create {
        set: {
            clerk_id: me.id
            number: number
            note: none
            discount: 5
        }
    }
}
```

`domains/billing/actions/annotate_invoice.jadpo`:

```jadpo check project=audit file=domains/billing/actions/annotate_invoice.jadpo
use billing/entities { Invoice, InvoiceNotFound }
use billing/types { InvoiceNote }

/// Notes something on an invoice.
action annotate_invoice(
    me: Principal.user,
    invoice_id: Invoice.id,
    note: InvoiceNote
) fails InvoiceNotFound -> Invoice {
    return attempt Invoice.update(invoice_id) {
        set: {
            note: note
        }
    }
}
```

`domains/billing/actions/invoice_changes.test.jadpo`:

```jadpo check project=audit file=domains/billing/actions/invoice_changes.test.jadpo
use billing/entities { Clerk, Invoice }
use billing/actions { annotate_invoice, hire_clerk, issue_invoice }

test "each change to an invoice comes back newest first" {
    var ada: Clerk = attempt hire_clerk("ada")
    var invoice: Invoice = issue_invoice(Principal.user(ada), "INV-1")
    attempt annotate_invoice(Principal.user(ada), invoice.id, "Paid by card")
    var page: Page<AuditEntry> = invoice_changes(Principal.user(ada), invoice.id, none)
    assert list.map(page.items, entry -> entry.change) == [AuditChange.updated, AuditChange.created]
    assert list.map(page.items, entry -> entry.action) == ["annotate_invoice", "issue_invoice"]
    assert list.map(page.items, entry -> list.map(entry.fields, change -> change.field)) == [
        ["note"],
        ["clerk_id", "number", "discount"]
    ]
    assert list.map(page.items, entry -> list.map(entry.fields, change -> change.after)) == [
        ["Paid by card"],
        [text.from(ada.id), "INV-1", "5"]
    ]
}

test "another clerk sees each change without the discount" {
    var ada: Clerk = attempt hire_clerk("ada")
    var bea: Clerk = attempt hire_clerk("bea")
    var invoice: Invoice = issue_invoice(Principal.user(ada), "INV-2")
    var page: Page<AuditEntry> = invoice_changes(Principal.user(bea), invoice.id, none)
    assert list.map(page.items, entry -> list.map(entry.fields, change -> change.field)) == [
        ["clerk_id", "number"]
    ]
}
```

A route can't send a history as it is: an `AuditEntry` isn't an
`Output`, so `output: Page<AuditEntry>` is
[`route.output_not_output`](../errors/route.output_not_output.md). An
action builds an `Output` of its own from the entries it reads.

### Retention and erasure

The entity's built-in purge schedule
([The purge schedule](12-jobs-and-events.md#the-purge-schedule)) deletes
each entry when its retention ends, oldest first, in the same batches as
the entity's other retention. Entries outlive their record otherwise: a
record your code deletes, or that its own retention or purge removes,
leaves its history until the history's own retention ends. The purge
schedule's own deletions and clearings write no entry.

A person's erasure deletes the history of every record it deletes, in
the same statement ([Erasure](15-personal-data.md#erasure)), and in the
history of every record it keeps puts `<erased>` in place of each value
that was theirs ([Erasure and the records it keeps](#erasure-and-the-records-it-keeps)).
The copies of a field with its own `retention:` go on its schedule
([A field with its own retention](#a-field-with-its-own-retention)). Nothing
else changes an entry. The permissions report lists which entities are
audited ([The permissions report](09-policy.md#the-permissions-report)).

A migration never removes an entry
([Removing data](05-data.md#removing-data)). What an entry holds of a
field retired or dropped since stays until its retention ends, and
`history` leaves it out for every caller, since the field's grants went
with it. The entries of an entity that is gone stay with nothing left to
purge them, so a person accepting its removal is told.

The audit trail records changes to data. Who exported or erased a
person, and who read sensitive fields, is kept as log events instead
([Access records](15-personal-data.md#access-records)).

### Sending audit entries elsewhere

When something subscribes to the built-in `AuditEntryRecorded` event, or
`publishing:` lists it, each entry is also emitted as that event, in the
same transaction, and travels through the outbox like any event
([Delivery: at least once, safe to repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)).
With nothing listening the event is never emitted. The database stays the
record of truth; the event is a copy. It holds an entry's fields after
`entity`, the entity's name, and `record_id`, the record's `id`. A
subscriber to it when no entity is audited is
[`subscriber.event_invalid`](../errors/subscriber.event_invalid.md), and
listing it in `publishing:` then is
[`publishing.invalid`](../errors/publishing.invalid.md).

A SIEM or log archive receives each entry through `publishing`
([Publishing events outward](12-jobs-and-events.md#publishing-events-outward)),
posted to its address as `jadpo.AuditEntryRecorded`, signed and retried:

```jadpo fragment
    publishing: {
        siem: {
            events: [AuditEntryRecorded]
        }
    }
```

Its `data` is the entry's fields as JSON: `entity`, `record_id`, then
`at` and every field of the entry, each time as RFC 3339 text and each
enum as its value's name.

## What an audit trail keeps
<!-- topic: what-an-audit-trail-keeps -->

What an audited entity's history keeps of personal data, files, passwords
and fields with a retention of their own, and what deleting or erasing
records does to it.

### Personal data in a history

A field marked `personal:`, or of a standard type that is personal data
whatever holds it, such as a `PhoneNumber` or an `Email`, is kept in its
history as a keyed hash, as logs keep it
([Marked fields in logs](15-personal-data.md#marked-fields-in-logs)), so the
history shows that an email changed, not what it was.

A [sealed field](15-personal-data.md#encrypted-fields) is in a history as
having changed, with no value before or after, so a history in clear holds
nothing the field sealed.

A `Password` is never in a history, since no record holds one
([How a secret is kept](19-standard-library.md#how-a-secret-is-kept)). A field
holding its `PasswordHash`, however deep, is in a history as a sealed field
is, as having changed with no value before or after. So no history, no
`AuditEntryRecorded` and no route built from one ever carries a password or
its hash.

### Files in a history

A `File` field's entry holds the file's id, name, size and digest, never its
bytes, nor the store and key they are kept under. Its `before` and `after` are
that JSON:

```text
{"id":"0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d","name":"prices.csv","size":18,"digest":"5f0c…"}
```

The `id` is the file's own, the one its key is made from, `name` is `null`
for a file your app put, `size` is in bytes, and `digest` is the BLAKE3 hash
of its bytes, which its ETag is made from. A `File` inside a structured
field, such as a `List<File>`, is kept the same way however deep. Erasure
deletes a file's bytes as it deletes or clears the field holding it
([Deleting and erasing](#deleting-and-erasing)), and a marked `File` field is a
keyed hash in the history like any marked field, which erasure replaces as
it replaces the person's other values (below).

### A field with its own retention

A history keeps a field's value no longer than the field's own `retention:`
does ([On a field](15-personal-data.md#on-a-field)). The purge schedule run
that clears the value on a record clears it from that record's entries too,
and each entry loses its copy at the first run once the field's `since:`, as
it was when the entry was written, is longer ago than `after:`, whether its
record is still there or not. The entry stays, with the field listed as
changed and no value before or after.

Here the address a visitor signed up from is kept for 30 days, on the record
and in its history alike:

```jadpo check project=audit-field-retention
config {
    signup_ip_retention: Duration {
        default: 30d
    }
    visitor_audit_retention: Duration {
        default: 2557d
    }
}

entity Visitor {
    id: Uuid
    decline data.personal_unread: "Read by code this example leaves out"
    signup_ip: IpAddress? {
        personal: PersonalData.online
        retention: {
            after: config.signup_ip_retention
            since: created_at
        }
    }
    created_at: Instant {
        generated: Generated.on_create
    }

    person: true

    audit: {
        retention: {
            after: config.visitor_audit_retention
        }
    }
}
```

Once a visitor signed up more than 30 days ago, `signup_ip` is `none` on the
record and in every entry of its history, which still says it changed.

### Deleting a person's records

A record that belongs to a person ([The person](15-personal-data.md#the-person))
is deleted in code as any other is, and its history is kept as any deleted
record's is: the delete's entry says which record went, who removed it and
when, and the entries before it keep their values until the history's own
`retention:` ends. Erasing the person later reaches neither, since the record
is gone; erasure deletes the history only of the records it deletes itself
([Retention and erasure](#retention-and-erasure)). A record the purge schedule
removes, by its `retention:`, its lifecycle's `purge:` or a cascade from
another's, goes with no entry, as every record the purge removes does. A
lifecycle's `delete` transition keeps the record, so it is an `.updated`
entry.

A shop's customers are people. Each order is theirs, deleted with them, and their
feedback is kept without them once they are erased.

`app.jadpo`:

```jadpo check project=audit-people file=app.jadpo
application {
    connections: {
        erasures: {
            driver: Driver.disk
            path: "/var/lib/shop/erasures"
        }
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
}
```

```jadpo check project=audit-people file=config.jadpo hidden
config {
    audit_retention: Duration {
        default: 2557d
    }
}
```

```jadpo check project=audit-people file=domains/shop/types/handle.jadpo hidden
/// What a customer goes by.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=audit-people file=domains/shop/types/ordered_item.jadpo hidden
/// What was ordered.
type OrderedItem = Text {
    max_length: 80
}
```

```jadpo check project=audit-people file=domains/shop/types/author_name.jadpo hidden
/// The name a customer's feedback is left under.
type AuthorName = Text {
    max_length: 80
}
```

```jadpo check project=audit-people file=domains/shop/failures/handle_taken.jadpo hidden
/// Someone has that handle already.
type HandleTaken = Failure {
    kind: FailureKind.conflict
}
```

`domains/shop/entities/customer.jadpo`:

```jadpo check project=audit-people file=domains/shop/entities/customer.jadpo
use shop/types { Handle }

/// Someone who buys, and may be erased.
entity Customer {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }

    person: true
}
```

`domains/shop/entities/order.jadpo`:

```jadpo check project=audit-people file=domains/shop/entities/order.jadpo
use shop/entities { Customer }
use shop/types { OrderedItem }

/// Something a customer ordered, whose every change is kept.
entity Order {
    id: Uuid
    customer_id: Customer.id {
        on_delete: OnDelete.cascade
    }
    item: OrderedItem

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }

    audit: {
        retention: {
            after: config.audit_retention
        }
    }
}
```

`domains/shop/entities/feedback.jadpo`, whose `author_name` is marked:

```jadpo check project=audit-people file=domains/shop/entities/feedback.jadpo migrate=initial
use shop/entities { Customer }
use shop/types { AuthorName }

/// What a customer thought, kept without them once they are erased.
entity Feedback {
    id: Uuid
    customer_id: Customer.id? {
        on_delete: OnDelete.cleared
    }
    author_name: AuthorName? {
        personal: PersonalData.identifying
    }
    stars: Int

    policy: {
        create: [Access.public]
        read: [Access.public]
    }

    audit: {
        retention: {
            after: config.audit_retention
        }
    }
}
```

```jadpo check project=audit-people file=domains/shop/actions/register_customer.jadpo hidden
use shop/entities { Customer }
use shop/failures { HandleTaken }

/// Adds a customer.
action register_customer(handle: Customer.handle) fails HandleTaken -> Customer {
    return attempt Customer.create {
        set: {
            handle: handle
        }
        conflict: {
            Customer.handle: HandleTaken
        }
    }
}
```

```jadpo check project=audit-people file=domains/shop/actions/order_item.jadpo hidden
use shop/entities { Customer, CustomerNotFound, Order }

/// Orders something for a customer.
action order_item(customer_id: Customer.id, item: Order.item) fails CustomerNotFound -> Order {
    return attempt Order.create {
        set: {
            customer_id: customer_id
            item: item
        }
    }
}
```

```jadpo check project=audit-people file=domains/shop/actions/leave_feedback.jadpo hidden
use shop/entities { Customer, CustomerNotFound, Feedback }

/// Keeps a customer's feedback.
action leave_feedback(
    customer_id: Customer.id,
    author_name: Feedback.author_name,
    stars: Feedback.stars
) fails CustomerNotFound -> Feedback {
    return attempt Feedback.create {
        set: {
            customer_id: customer_id
            author_name: author_name
            stars: stars
        }
    }
}
```

`domains/shop/actions/cancel_order.jadpo`, an ordinary delete:

```jadpo check project=audit-people file=domains/shop/actions/cancel_order.jadpo
use shop/entities { Order, OrderNotFound }

/// Cancels an order.
action cancel_order(order_id: Order.id) fails OrderNotFound -> Unit {
    attempt Order.delete(order_id)
}
```

`domains/shop/actions/cancel_order.test.jadpo`:

```jadpo check project=audit-people file=domains/shop/actions/cancel_order.test.jadpo
use shop/entities { Customer, Order }
use shop/actions { order_item, register_customer }

test "a cancelled order's history is kept" {
    var ada: Customer = attempt register_customer("ada")
    var order: Order = attempt order_item(ada.id, "teapot")
    attempt cancel_order(order.id)
    var page: Page<AuditEntry> = Order.history(order.id)
    assert list.map(page.items, entry -> entry.change) == [AuditChange.deleted, AuditChange.created]
    assert list.map(page.items, entry -> entry.action) == ["cancel_order", "order_item"]
}
```

### Changes a delete's cascade makes

A `delete` in your code whose cascade deletes an audited record, or whose
`OnDelete.cleared` reference changes one, writes an entry for each record it
changes, in the same transaction, however deep the cascade goes. A record it
deletes has a `.deleted` entry, holding its values before as any delete's
does; a record it keeps has an `.updated` entry holding what the database
changed, the reference `none` after. Each names the delete that caused it:
`cause_entity` is the deleted record's entity, by name, and `cause_id` its
`id`. The purge schedule's deletions, and what they cascade to, write none.

`domains/shop/actions/remove_customer.jadpo` deletes a customer, which deletes
their orders and clears `customer_id` on their feedback:

```jadpo check project=audit-people file=domains/shop/actions/remove_customer.jadpo
use shop/entities { Customer, CustomerNotFound }

/// Removes a customer, with their orders.
action remove_customer(customer_id: Customer.id) fails CustomerNotFound -> Unit {
    attempt Customer.delete(customer_id)
}
```

`domains/shop/actions/remove_customer.test.jadpo`:

```jadpo check project=audit-people file=domains/shop/actions/remove_customer.test.jadpo
use shop/entities { Customer, Feedback, Order }
use shop/actions { leave_feedback, order_item, register_customer }

test "each change a delete's cascade makes is kept, with the delete that made it" {
    var ada: Customer = attempt register_customer("ada")
    var order: Order = attempt order_item(ada.id, "teapot")
    var feedback: Feedback = attempt leave_feedback(ada.id, "Ada", 5)
    attempt remove_customer(ada.id)
    var order_history: Page<AuditEntry> = Order.history(order.id)
    assert list.map(order_history.items, entry -> entry.change) == [
        AuditChange.deleted,
        AuditChange.created
    ]
    assert list.map(order_history.items, entry -> entry.action) == ["remove_customer", "order_item"]
    assert list.map(order_history.items, entry -> entry.cause_entity) == ["Customer", none]
    assert list.map(order_history.items, entry -> entry.cause_id) == [ada.id, none]
    var feedback_history: Page<AuditEntry> = Feedback.history(feedback.id)
    assert list.map(feedback_history.items, entry -> entry.change) == [
        AuditChange.updated,
        AuditChange.created
    ]
    assert list.map(
        feedback_history.items,
        entry -> list.map(entry.fields, change -> change.field)
    ) == [["customer_id"], ["customer_id", "author_name", "stars"]]
    assert list.map(feedback_history.items, entry -> entry.cause_id) == [ada.id, none]
}
```

### Erasure and the records it keeps

An erasure that keeps an audited record, anonymised or retained, keeps its
history: each entry still says what kind of change it was, who made it,
when and through which action. In every entry, each value that was the
erased person's becomes the text `<erased>`: the reference to them, and each
marked field erasure clears on the record, which on a retained record is
none. Every other value stays. No reference's or marked field's value can
read `<erased>`, since each is a UUID or a hash. The erasure writes no entry
of its own, since who erased a person is an
[access record](15-personal-data.md#access-records), and a record it deletes
takes its history with it.

`domains/shop/actions/forget_customer.jadpo`:

```jadpo check project=audit-people file=domains/shop/actions/forget_customer.jadpo
use shop/entities { Customer, CustomerNotFound }

/// Erases a customer.
action forget_customer(customer_id: Customer.id) fails CustomerNotFound -> Unit {
    attempt Customer.erase(customer_id)
}
```

`domains/shop/actions/forget_customer.test.jadpo`:

```jadpo check project=audit-people file=domains/shop/actions/forget_customer.test.jadpo
use shop/entities { Customer, Feedback, Order }
use shop/actions { leave_feedback, order_item, register_customer }

test "erasing a customer keeps their feedback's history without them" {
    var ada: Customer = attempt register_customer("ada")
    var order: Order = attempt order_item(ada.id, "teapot")
    var feedback: Feedback = attempt leave_feedback(ada.id, "Ada", 5)
    attempt forget_customer(ada.id)
    var feedback_history: Page<AuditEntry> = Feedback.history(feedback.id)
    assert list.map(feedback_history.items, entry -> entry.change) == [AuditChange.created]
    var kept_changes: List<AuditFieldChange> = list.flatten(
        list.map(feedback_history.items, entry -> entry.fields)
    )
    assert list.map(kept_changes, change -> change.field) == ["customer_id", "author_name", "stars"]
    assert list.map(list.keep_first(kept_changes, 1), change -> change.after) == ["<erased>"]
    assert list.map(list.keep_last(kept_changes, 1), change -> change.after) == ["5"]
    var order_history: Page<AuditEntry> = Order.history(order.id)
    assert order_history.items == []
}
```

The feedback's history still says it was created, with three fields, and the
reference to Ada reads `<erased>`, as her name's hash does in a deployed app;
its stars stay as they were.

A copy of an entry already sent as `AuditEntryRecorded` keeps what it held,
as an event does whose field has no retention of its own
([When it runs](15-personal-data.md#when-it-runs)).

## Telemetry
<!-- topic: telemetry -->

The generated runtime reports what it does as OpenTelemetry traces,
metrics and logs, the open standard most monitoring tools accept, over
its protocol, OTLP, as JSON over HTTP. With no `telemetry:` section,
nothing is sent. To send it, add one to `application { }`. It isn't a
connection, because there is one protocol and no vendor-specific code: a
vendor is an endpoint and a header. Its host is listed in the network
report as `telemetry`
([The network report](11-integrations.md#the-network-report)).

Here telemetry goes to Honeycomb:

```jadpo check project=telemetry file=app.jadpo
application {
    telemetry: {
        endpoint: config.telemetry_endpoint
        credential: {
            header: "x-honeycomb-team"
            value: config.telemetry_key
        }
        send: {
            traces: true
            metrics: true
            logs: LogLevel.info
        }
        detail: {
            full_traces: [Trace.failures, Trace.faults, Trace.slow, Trace.new_paths]
            samples: {
                per_path: 1
                every: 1m
            }
        }
    }
}
```

```jadpo check project=telemetry file=config.jadpo hidden
config {
    telemetry_endpoint: Url
    telemetry_key: SecretText {
        secret: true
    }
}
```

`endpoint:` is a `Url` setting, the collector's address, to which each
signal's path is added (`/v1/traces`, `/v1/metrics`, `/v1/logs`).
`credential:` names the header the service reads its key from and a
secret setting holding the key. Anything else in the section is
[`telemetry.settings_invalid`](../errors/telemetry.settings_invalid.md).

### `send:`, which signals go out

`send:` says which signals go out, and the lowest level of log sent.
Leave it out and traces and metrics are sent, with logs from
`LogLevel.warn`. The logs are the runtime's own events
([Logging](04-failures.md#logging)): a fault behind a 500 is an error, an
alert a warning, a failure that ends a request and an access record
information.

### `detail:`, how much of each request

`detail:` says how much of each request is sent. `full_traces:` lists
when a request's whole trace is sent: it failed, it faulted, it crossed a
threshold's per-request limit, or its path is new to this process.
`samples:` says how many ordinary traces each path sends, `per_path:`
within `every:`, so there is always a normal request to compare a bad
one with. Every other request sends its metrics alone. The values in the
example are what you get by default, as [Monitoring](#monitoring)
describes. A request's path is its `path_key` ([Path IDs](#path-ids)),
and one no route took is counted by its method.

### The standard variables

Leave `endpoint:` out and the runtime reads `OTEL_EXPORTER_OTLP_ENDPOINT`;
leave `credential:` out and it sends the headers
`OTEL_EXPORTER_OTLP_HEADERS` lists, comma-separated `name=value` pairs.
So a host that sets both needs nothing else, and your app's code can't
read them. A deployable whose section has nowhere to send doesn't start,
naming the variable to set.

### What is sent

- **Traces.** One span for each request, named after its route (`POST
  /todos`), and under it one for each action (`create_todo`), query
  (`todos_for_owner`), read, write and provider call, nested as they
  ran. A request's trace is its own, and continues a caller's
  `traceparent` only for a trusted caller
  ([Trace context and request IDs from outside](#trace-context-and-request-ids-from-outside)).
  A schedule's run is a trace of its own, its root span named after the
  schedule (`schedule census`); a delivery is a span of the trace of
  the action that emitted its event, under that action's span, named
  after its subscriber (`subscriber remind`) and carrying the
  event's type, the delivery's id and the state its record was left in.
  Under each are the spans of the work it did, as under a request. Their
  whole traces are sent as a request's are, by `detail:`, a schedule or a
  subscriber counting as a path.
- **Metrics.** Each request's duration by route, status, failure and
  path (`http.server.request.duration`), each action's
  (`jadpo.run.duration`), each query's, read's and write's
  (`jadpo.query.duration`), provider calls and their durations
  (`jadpo.provider.calls`), failures by code (`jadpo.failures`) and
  rate-limit refusals (`jadpo.rate_limit.refusals`), each duration
  histogram with a bucket at every threshold's duration, and the
  payloads dropped while the collector couldn't be reached
  (`jadpo.telemetry.dropped`, [below](#when-the-collector-cant-be-reached)).
  Each schedule run's and delivery's duration is `jadpo.run.duration`
  with `jadpo.kind` `schedule` or `subscriber`, and its failure
  `jadpo.failures`, by `jadpo.name` as a threshold names it
  (`home.census`); a due run's
  lateness, its start less its due time, is `jadpo.schedule.delay`.
  Each tick adds its own: each schedule's skipped ticks
  (`jadpo.schedule.skipped`, by `jadpo.reason`), the deliveries waiting
  for each subscriber and how long the oldest has waited since its event
  (`jadpo.delivery.waiting` and `jadpo.delivery.oldest_waiting`, which a
  threshold's `oldest_waiting:` reads), and the unfinished records of
  actions with several changing calls (`jadpo.steps.unfinished` and
  `jadpo.steps.oldest_unfinished`, by `jadpo.store`).
  They are sent with delta temporality, one request's, run's or tick's
  worth at a time, which a collector adds up.
- **Logs.** The runtime's own events at the levels `send:` gives, an
  alert a tick raises among them
  ([Watching schedules](12-jobs-and-events.md#watching-schedules)).
- **No values from your app's data,** unless you add them deliberately.
  Spans carry names, identifiers and failure codes, never field values,
  and a log event's fields follow the log's rules
  ([Logging](04-failures.md#logging)). The two deliberate ways to add a
  value are custom metric labels and `telemetry.note`, below, and both
  refuse personal fields.
- **Jadpo's own data, to every provider.** The build id travels as
  `jadpo.build`, and each action's and query's place in the source, its
  stable identity and its domain's name as `jadpo.source`,
  `jadpo.identity` and `jadpo.name`. A monitoring product decodes them
  against the build's manifest, which a deploy gives it through [the
  manifest protocol](#the-manifest-protocol).

Health checks send nothing. A payload the collector refuses is counted
in the host's log as `telemetry.send_failed` and never sent again. What
a tick did goes once it has ended, and the tick waits for it, so a tick
run as a command of its own sends before it ends; what a delivery after
a response did goes once its invocation's work has ended.

### When the collector can't be reached

Telemetry never holds up a request, or fails one: it is sent after the
response, and while the collector can't be reached what would have been
sent waits. That is what an installation running without the internet,
or through a collector's restart, depends on.

- **What waits.** A payload the collector doesn't answer, or answers
  `429`, `502`, `503` or `504`, as OTLP says to try again after, is kept
  exactly as it would have been sent, with its signal and nothing else.
  So it holds nothing the telemetry rules above wouldn't send, and never
  the credential, which is added as each payload goes.
- **When it is tried again.** After one second, doubling to a minute
  while the collector still can't be reached. Meanwhile each new payload
  waits behind the others without a try. Once the wait is over, the next
  request or tick sends what waits, oldest first, 20 payloads a send,
  with what is new behind it.
- **Where it waits.** A native deployable keeps it on disk, one file a
  payload, readable by the app's user only, in a folder of its own for
  each deployable and destination below the folder
  `JADPO_TELEMETRY_BUFFER` names, or else `jadpo-telemetry` in the
  system's temporary folder. Every worker, and every process of that
  deployable sending to the same endpoint with the same credential,
  shares it, and a process that starts sends what one before it left. A
  folder it can't make, or one other users can write to, isn't used: the
  deployable logs `telemetry.unsent_in_memory` with why as it starts and
  keeps its payloads in memory. A Worker keeps them in its isolate's
  memory, and `jadpo dev --export-telemetry` on disk in
  `build/dev/telemetry/unsent/`.
- **How much.** At most 64 MiB on disk, and 4 MiB in memory. Past that
  the oldest is dropped first, and a payload larger than the whole bound
  is dropped itself.
- **What was dropped is counted.** `jadpo.telemetry.dropped`, a counter of
  payloads by `jadpo.signal` (`traces`, `metrics` or `logs`), goes in a
  metrics payload of its own once the collector takes something again,
  and is counted off only once it is taken, so the count itself is never
  dropped. The host's log says so meanwhile: `telemetry.send_failed`
  gives how many sends failed, how many payloads wait and how many were
  dropped, with the endpoint's origin and never a header.

### Trace context and request IDs from outside

Jadpo's own `request_id` and trace stay primary. Every request gets both,
whatever its caller sends, so a caller can't choose which trace a request
joins or make two requests share an id. What a caller sends about its own
trace is kept beside them:

- **A trusted caller's `traceparent` is continued.** `trusted_apps:`
  lists the services, by their `subject:` as text
  ([Services](08-identity.md#services)), that are other apps of the same
  installation. A request one of them signs in with its key, or the token
  its key was exchanged for, on a route that signs its caller in, is a
  span of the trace its `traceparent` names, so a request through several
  of your apps reads as one trace.
- **Anyone else's is linked.** A request from any other caller, signed in
  or not, starts a trace of its own, and its root span carries a span link
  to the trace its `traceparent` named. The collector shows the two side by
  side, and neither can rewrite the other.
- **Other schemes' IDs are kept, never merged.** A request's B3 trace id
  (`b3`, or `X-B3-TraceId`), Jaeger's `uber-trace-id`, `X-Amzn-Trace-Id`'s
  root, `X-Cloud-Trace-Context`'s trace id, `X-Request-Id`,
  `X-Correlation-Id` and Cloudflare's `cf-ray` are each kept on its root
  span as `jadpo.external_id.<source>`: `b3`, `uber_trace_id`,
  `amzn_trace_id`, `cloud_trace_context`, `request_id`, `correlation_id`
  and `cf_ray`. Search for one in the collector and you find every request
  it came with, so an id a client reuses finds all of them.
- **A provider's own request ID goes on its call.** A package names the
  header its provider's answers carry a request ID in, and the one its
  webhooks carry one in ([`provider.jadpo`](11-integrations.md#how-the-api-is-reached-providerjadpo)):
  Stripe's `Request-Id`, GitHub's `X-GitHub-Delivery`. Each call's span
  keeps the ID its answer carried, and a webhook's request the ID its
  delivery carried once its signature checks, as
  `jadpo.provider.request_id`, which is what the provider's support asks
  for.

```jadpo check project=trace-context file=app.jadpo
use accounts/entities { Service }
use accounts/types { ServiceStatus }

application {
    telemetry: {
        trusted_apps: ["orders", "billing"]
    }
}

principal {
    service: {
        subject: Service.name
        active: Service.status == ServiceStatus.active
    }
}
```

```jadpo check project=trace-context file=authentication.jadpo hidden
authentication {
    service_key: {}
}
```

```jadpo check project=trace-context file=domains/accounts/types/service_status.jadpo hidden
/// Whether another app may still call in.
type ServiceStatus = Enum {
    active
    disabled
}
```

```jadpo check project=trace-context file=domains/accounts/types/service_name.jadpo hidden
/// Another app's name, which its key signs it in as.
type ServiceName = Text {
    min_length: 1
    max_length: 100
}
```

```jadpo check project=trace-context file=domains/accounts/entities/service.jadpo hidden migrate=initial
use accounts/types { ServiceName, ServiceStatus }

/// Another app of the installation that calls this one.
entity Service {
    id: Uuid
    name: ServiceName {
        unique: true
    }
    status: ServiceStatus

    policy: {
        create: [Access.system]
        read: [id]
    }
}
```

```jadpo check project=trace-context file=domains/accounts/types/service_view.jadpo hidden
use accounts/entities { Service }

/// What another app reads of itself.
type ServiceView = Output {
    pick: [Service.name]
}
```

```jadpo check project=trace-context file=domains/accounts/queries/this_service.jadpo hidden
use accounts/entities { Service, ServiceNotFound }
use accounts/types { ServiceView }

/// The service a key belongs to.
query this_service(service: Principal.service) fails ServiceNotFound -> ServiceView {
    from: Service
    where: Service.id == service.id
    missing: ServiceNotFound
}
```

```jadpo check project=trace-context file=domains/accounts/failures/service_taken.jadpo hidden
/// Another app already has this name.
type ServiceTaken = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=trace-context file=domains/accounts/actions/add_service.jadpo hidden
use accounts/entities { Service }
use accounts/types { ServiceName, ServiceStatus }
use accounts/failures { ServiceTaken }

/// Adds another app of the installation, and gives it its first key.
action add_service(name: ServiceName) fails ServiceTaken -> ServiceKey {
    var service: Service = attempt Service.create {
        set: {
            name: name
            status: ServiceStatus.active
        }
        conflict: {
            Service.name: ServiceTaken
        }
    }
    return Service.issue_key(service.id, clock.now + 30d)
}
```

```jadpo check project=trace-context file=domains/accounts/routes/me.jadpo hidden
use accounts/types { ServiceView }
use accounts/queries { this_service }

/// What another app of the installation reads of itself.
routes Me {
    prefix: /me

    /// The calling app, as this one knows it.
    GET / {
        output: ServiceView
        run: this_service(current_principal.service)
    }
}
```

Here a request the `orders` app signs in with its key continues the trace
it names; a partner's, signed in as another service, is linked. With no
`trusted_apps:`, and with no `telemetry:` section, every caller's
trace is linked.

Every one of these headers is the caller's word, so each is read only
when it comes as one line of at most 256 bytes in its own format: a
`traceparent` as W3C Trace Context writes it, B3's trace id as 16 or 32
hex digits, Jaeger's as up to 32, AWS's root as `1-` and 8 and 24 hex
digits, Google's as 32, a ray as 16 hex digits and its data centre, and
an ID with no format of its own, as `X-Request-Id`, `X-Correlation-Id`
and a provider's are, as 1 to 128 visible characters with no spaces.
Anything else, two lines of one header among it, is refused and never
stored; the request is answered as if it hadn't been sent.

#### Jadpo's own calls to the apps it trusts

A connection's name in `trusted_apps:` marks another app of the
installation too, the one that connection calls or publishes to. Each
call through it sends `traceparent`, naming the call's own span, so the
app it calls continues the trace beneath it once it trusts the caller in
turn. One list says both: which apps' calls this app continues, and which
apps it calls with its trace.

Here the `orders` app calls the app above, `invoicing`, through a
package made from its API ([Packages from other Jadpo apps](11-integrations.md#packages-from-other-jadpo-apps)),
signed in with the key `invoicing` gave it. Each list names the other
app, so an `orders` request's trace continues through `invoicing` as one
trace:

```jadpo check project=trace-orders file=app.jadpo
application {
    connections: {
        invoicing: {
            package: Invoicing.v1
            domains: [ordering]
            host: config.invoicing_url
            credential: config.invoicing_service_key
        }
    }
    telemetry: {
        trusted_apps: ["invoicing"]
    }
}
```

```jadpo check project=trace-orders file=config.jadpo hidden
config {
    /// The key the invoicing app gave this one.
    invoicing_service_key: Text {
        secret: true
    }
    /// Where the invoicing app's API is.
    invoicing_url: Url
}
```

```jadpo check project=trace-orders file=policy.jadpo hidden
use ordering

policy {
    actions: {
        ordering.check_account: [Access.public]
    }
}
```

```jadpo check project=trace-orders file=domains/ordering/failures/account_missing.jadpo hidden
/// The invoicing app doesn't know this one.
type AccountMissing = Failure {
    kind: FailureKind.not_found
}
```

```jadpo check project=trace-orders file=domains/ordering/actions/check_account.jadpo hidden
use app { invoicing }
use ordering/failures { AccountMissing }

/// Asks the invoicing app whether it knows this one.
action check_account() fails AccountMissing -> Unit {
    attempt invoicing.me.list() {
        service_not_found: AccountMissing
    }
}
```

```jadpo check project=trace-orders file=domains/ordering/routes/account_checks.jadpo hidden
use ordering/actions { check_account }

/// Checks this app is known where it is billed.
routes AccountChecks {
    prefix: /account-checks

    /// Asks the invoicing app what it knows of this one.
    POST / {
        authentication: RouteAuthentication.none
        status: SuccessStatus.no_content
        run: check_account()
    }
}
```

```jadpo check project=trace-orders file=packages/invoicing/v1/package.jadpo hidden
/// invoicing, imported from its OpenAPI document.
package Invoicing.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=trace-orders file=packages/invoicing/v1/provider.jadpo hidden
/// How invoicing is reached and called.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    error_code: "error.code"
    imported: {
        file: "../invoicing"
        digest: "sha256:fcea4fc63b72d7cd6727a98d2146845736b5277f2661d6edb9f213073741183c"
    }
}
```

```jadpo check project=trace-orders file=packages/invoicing/v1/resources/me.jadpo hidden
/// What another app of the installation reads of itself.
public resource me {
    /// The calling app, as this one knows it.
    list: {
        method: HttpMethod.get
        path: "/me"
        output: ServiceView
        changes: false
        failures: [ServiceNotFound]
        source: PackageSource.imported
    }
}
```

```jadpo check project=trace-orders file=packages/invoicing/v1/types/service_view.jadpo hidden
/// What another app reads of itself.
public type ServiceView = Object {
    name: Text {
        min_length: 1
        max_length: 100
    }
}
```

```jadpo check project=trace-orders file=packages/invoicing/v1/failures/service_not_found.jadpo hidden
public type ServiceNotFound = Failure {
    kind: FailureKind.not_found
}
```

```jadpo check project=trace-orders file=packages/invoicing/v1/surface.jadpo_record hidden
// Generated by Jadpo from this package's code; update it with `jadpo package check`, never by hand.
record surface 1

package Invoicing.v1
    /// invoicing, imported from its OpenAPI document.
    file package.jadpo
    kind provider
    version 1.0.0
    licence proprietary
    jadpo 1.0

provider
    /// How invoicing is reached and called.
    file provider.jadpo
    protocol json_http
    credential bearer

operation me.list
    /// The calling app, as this one knows it.
    file resources/me.jadpo
    request GET /me
    output ServiceView
    fails ServiceNotFound
    source imported

type ServiceView = Object
    /// What another app reads of itself.
    file types/service_view.jadpo
    name: Text { min_length: 1, max_length: 100 }

failure ServiceNotFound
    file failures/service_not_found.jadpo
    kind not_found
    code service_not_found
```

```jadpo check project=trace-orders file=jadpo.lock hidden
// Generated by Jadpo from the installed packages; update it with `jadpo package add`, `update` or `remove`, never by hand.
record lock 1

package Invoicing.v1 version 1.0.0 app ../invoicing digest sha256:be8c519edc889942b94ec81ea74c7c69ebcf5217dc77aefd30bf5328f4175929
```

- **Only to an app you trust.** A provider's connection isn't named in
  `trusted_apps:`, so a call to Stripe carries no trace context, and
  a model's call through `ai` never does. Its span is recorded as every
  call's is, with its timing, status, failure and the provider's request
  ID, but nothing about your trace leaves.
- **`traceparent` alone.** `tracestate` is never sent, since what other
  vendors keep in it isn't Jadpo's to pass on. The header names the
  call's span in the trace of the work that made it: the request's own,
  which continues its caller's only when that caller is trusted, or a
  subscriber's or a schedule's run.
- **Published events by the same rule.** An event published through a
  connection `trusted_apps:` names
  ([Publishing events outward](12-jobs-and-events.md#publishing-events-outward))
  goes with `traceparent` naming its delivery's span: a webhook's header,
  or a queue message's `traceparent` member. Any other destination, and
  every address a customer registers for [outgoing
  webhooks](#outgoing-webhooks), is sent the event with no trace context,
  and its delivery is still a span of the event's trace.

A name in `trusted_apps:` is a service's `subject:` or the name of a
connection a call or `publishing:` goes through. In an app no service
signs in to, each must name a connection; one that names neither, or
anything but text in the list, is
[`telemetry.settings_invalid`](../errors/telemetry.settings_invalid.md).
So is `trusted_callers:`, the list's old name, and the error renames it
`trusted_apps:`.

### Custom metrics

You declare your own metrics in a domain's `monitoring.jadpo`
([Project layout](01-project-layout-and-modules.md#project-layout)) and
record them in that domain's actions:

```jadpo check project=telemetry file=domains/billing/monitoring.jadpo
/// Checkouts that completed, by subscription level.
metric checkouts_completed = Counter {
    by: [subscription_level]
}
```

```jadpo check project=telemetry file=domains/billing/types/subscription_level.jadpo hidden
/// What an account pays for.
type SubscriptionLevel = Enum {
    free
    paid
}
```

```jadpo check project=telemetry file=domains/billing/actions/complete_checkout.jadpo
use billing/types { SubscriptionLevel }

/// Completes a checkout at `subscription_level`.
action complete_checkout(subscription_level: SubscriptionLevel) {
    telemetry.checkouts_completed.add(1, subscription_level: subscription_level)
    telemetry.note(subscription_level: subscription_level)
}
```

A metric is one of three kinds:

- a `Counter`, a count that only rises, recorded with `add` and an `Int`;
- a `Measure`, a distribution such as a duration or an amount, recorded
  with `record` and an `Int`, a `Decimal` or a `Duration`, in
  milliseconds;
- a `Gauge`, a value at a moment, recorded with `set` and an `Int` or a
  `Decimal`.

A metric's labels, its `by:`, may only be enums and `Bool`, so the
number of series stays bounded, and each is given at every record. A
metric is sent under its domain's name and its own,
`billing.checkouts_completed`, with its `///` line as its description.

`telemetry.note(name: value)` adds an attribute to the current trace,
for a fact no span carries. It takes text, numbers, `Bool` and enums. A
personal field given as a label or an attribute, or a value of a type
that is personal data whatever holds it, such as an `Email`, is a
compile error
([`telemetry.personal_data`](../errors/telemetry.personal_data.md)).
There are no custom spans, because every action and query is already
one. A declaration that doesn't read is
[`telemetry.metric_invalid`](../errors/telemetry.metric_invalid.md), and
a call that doesn't match it
[`telemetry.record_invalid`](../errors/telemetry.record_invalid.md).

### In development

`jadpo dev` exports nothing unless you give it `--export-telemetry`. It
keeps every trace, metric and log on your machine, whatever `detail:`
sends, and you read them with `jadpo traces`, `jadpo metrics` and `jadpo
logs`
([Traces, metrics and logs in development](17-debugging-and-review.md#traces-metrics-and-logs-in-development)).

## The manifest protocol
<!-- topic: manifest-protocol -->

A monitoring product shows a request's spans by the names in your source
when it holds the manifest of the build that sent them. The manifest
protocol is how every product is given it, in one published form, so
that every product decodes `jadpo.build`, `jadpo.identity` and
`jadpo.source` the same way. A vendor still needs nothing but an
endpoint and a header: the product serves the protocol below the
telemetry endpoint, and reads the same credential.

Run `jadpo manifest send` as you deploy
([`jadpo manifest`](14-tooling.md#jadpo-manifest)). It sends each
deployable's manifest, reading the endpoint and credential as the
deployed app does. The deployed app itself carries no manifest and
serves nothing about its structure
([Production builds](18-records-and-manifest.md#production-builds)).

| Request | Answers |
|---|---|
| `PUT jadpo/v1/builds/{build}` | `201` with `{ "build": "b_9a1f03c6d2e4" }` when the product didn't hold the build, `200` when it did. The body is the build's manifest |
| `GET jadpo/v1/builds/{build}` | `200` with the build's manifest, as it was first sent |

Each path is added to the endpoint as `/v1/traces` is, so with the
endpoint `https://api.honeycomb.io` a build is sent to
`https://api.honeycomb.io/jadpo/v1/builds/b_9a1f03c6d2e4`. The body is
JSON, and so is every answer. A product keeps the first manifest it is
sent for a build and never replaces it, so sending again is safe and
can't change how an old build's telemetry reads. A failure has the body
`{ "error": { "code": "…", "message": "…" } }`:

- `401 unauthorised`: the credential is missing or wrong;
- `404 build_not_found`: no manifest is held for that build;
- `413 too_large`: a manifest over 16 MiB;
- `422 manifest_invalid`: the body isn't this protocol's manifest, or it
  names another build than its path.

A manifest holds only what decoding needs. It has the build's id,
deployable, target and compiler, and a node for each declaration the
deployable reaches that has a place in your source:

```json
{
  "build": "b_9a1f03c6d2e4",
  "compiler": "X.Y.Z",
  "deployable": "api",
  "nodes": [
    {
      "domain": "planning",
      "file": "domains/planning/actions/complete_todo.jadpo",
      "id": "action complete_todo",
      "kind": "action",
      "lines": [4, 22],
      "name": "complete_todo"
    }
  ],
  "protocol": 1,
  "target": "wasm"
}
```

Each node is the build manifest's node of the same key
([What a node holds](18-records-and-manifest.md#what-a-node-holds))
without its description, digest or edges. An app with roles held across
the whole application also has `roles`, what each may see
([Who may read the telemetry](#who-may-read-the-telemetry)). The JSON is canonical:
members sorted, nodes in key order, no timestamps. So everything in it
is decided by the build id. `protocol` changes only when a member is
removed or changes meaning, as the build manifest's `format` does, and a
product leaves alone a member it doesn't know.

The attributes decode like this:

- **`jadpo.build`**, on every payload's resource, is the build whose
  manifest is at `builds/{build}`.
- **`jadpo.identity`**, on each action's and query's span, is a node's
  `id`. It stays the same across builds while the declaration keeps its
  name, and a rename keeps it too
  ([Stable identity](18-records-and-manifest.md#stable-identity)).
- **`jadpo.source`** is `file:line`, a line of `file` in that build. The
  node it falls in is the node of that `file` whose `lines` hold it, the
  narrowest when several do.
- **`jadpo.path`**, on a request's root span, is a path through the
  build ([Path IDs](#path-ids)), read against the manifest's `routes`
  and its callables' `flow`, below. `jadpo.path_key` needs no decoding:
  requests that went the same way through the same code share it, in
  any build.

A manifest also holds the control flow `jadpo.path` is read against, an
addition, so `protocol` stays 1: `routes`, the build's route table in
order, each with its `id`, `file`, `line` and the action it `runs`, and
on each callable's node its `flow`. Here is `welcome_guest`'s, from the
lobby above ([Path IDs](#path-ids)):

```json
{
  "blocks": [
    [
      {
        "arms": [{ "add": 1, "block": 2, "branch": 0, "condition": 1, "line": 14 }],
        "else": { "block": 3, "branch": 1, "line": 14 },
        "if": 14
      },
      { "kind": "function", "line": 18, "names": "function lobby.salutation_for", "site": 9 },
      { "line": 17, "return": 7 }
    ],
    [],
    [{ "kind": "reject", "line": 15, "names": "type lobby.NoGuest", "site": 6 }],
    []
  ],
  "calls": [[9, "function lobby.salutation_for"]],
  "identity": "41b3b106ac39f9cd",
  "sites": 12,
  "ways": 2
}
```

A path is a number in mixed radix: its first digit is its remainder by
the first radix, and the quotient holds the rest, read the same way. In
order, the digits are the route's place in `routes` (its radix is how
many routes there are), whether its action ran (2), then its action's
frame. A frame's digits are how it ended (`sites` + 2: 0 ran to its end
or returned, 1 plus the site it stopped at, `sites` + 1 its entry); the
way through its body (`ways`, unless that is 0), then, for each of its
`cuts`, whether that segment was reached (2) and its way (the cut's
ways); for each of its `turns`, the set of ways its turns took as bits
(2 to the region's ways) when it has at most 63 ways, or else its first
turn's way plus one, or 0 (its ways plus one); for each of its `calls`,
whether it ran (2); and then each call that ran, in that order, as a
frame of its callee, but for a call to a callable already above it,
which has none. `blocks` holds the body's steps in the order they run,
block 0 the body's, each step naming the blocks it holds by number, to
draw the way. A step is a `site` (its `line`, its `kind` and what it
`names`), an `if` (each arm's `condition` block and way, and its
`else`), a `match` (its `subject` block and a way for each arm), a
`right` (an `and` or `or` whose right side holds a choice: its `left`
block, then the `add` working out its right side's `block` adds), a
`loop` (a `for`'s body, or an `inline` function's, with its `region`,
its `block` and what a `return` inside it adds as it `leave`s through
it), a `return` or a `cut`; a way has its `branch`, `line`, `add` and
`block`. At each choice, the way taken is the one whose `add` is the
largest at most what is left of the body's way, and its `add` is taken
off. Counts past 2^53 are written as decimal text.

`jadpo manifest protocol <endpoint>` is the protocol's conformance test.
A monitoring product runs it in its own CI against its own endpoint,
needing only `jadpo` at the release it targets. It sends a sample build
whose id no build has, `b_000000000000`, and checks every answer above:
the first manifest is kept, one naming another build and one that isn't
a manifest are refused, and an unknown build isn't found. With
`OTEL_EXPORTER_OTLP_HEADERS` set, it sends that credential, and a request
without it must be refused.

### Who may read the telemetry

A monitoring product may show an app's telemetry to the app's own
people, its staff, each seeing what their role may. It needs no
permission system of its own for that: the manifest it is given carries
the app's roles and what each may see, read from the app's own
[policy](09-policy.md).

Here a library's staff hold a role across the whole application. Its
admins may add books, and its front desk may only read them:

```jadpo check project=telemetry-readers file=domains/desk/entities/staff_member.jadpo
use desk/entities { Patron }
use desk/types { StaffRole }

/// A patron who works at the library.
entity StaffMember {
    id: Uuid
    patron_id: Patron.id {
        on_delete: OnDelete.cascade
    }
    role: StaffRole

    membership: {
        scope: MembershipScope.application
        member: patron_id
        role: role
    }

    policy: {
        create: [StaffRole.admin]
        read: [StaffRole.admin, patron_id]
    }
}
```

```jadpo check project=telemetry-readers file=domains/desk/entities/book.jadpo
use desk/types { StaffRole, Title }

/// A book on the shelves.
entity Book {
    id: Uuid
    title: Title

    policy: {
        create: [StaffRole.admin]
        read: [StaffRole.admin, StaffRole.front_desk]
    }
}
```

```jadpo check project=telemetry-readers file=app.jadpo hidden
use desk/entities { Patron }

application {
    telemetry: {
        endpoint: config.collector
    }
}

principal {
    user: {
        subject: Patron.email
    }
}
```

```jadpo check project=telemetry-readers file=config.jadpo hidden
config {
    collector: Url
}
```

```jadpo check project=telemetry-readers file=domains/desk/entities/patron.jadpo hidden
/// Someone with a library card.
entity Patron {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.system]
        read: [id]
    }
}
```

```jadpo check project=telemetry-readers file=domains/desk/types/staff_role.jadpo hidden
/// What a member of staff does.
type StaffRole = Enum {
    admin
    front_desk
}
```

```jadpo check project=telemetry-readers file=domains/desk/types/title.jadpo hidden
/// A book's title.
type Title = Text {
    max_length: 200
}
```

```jadpo check project=telemetry-readers file=domains/desk/types/book_card.jadpo hidden
use desk/types { Title }

/// A book as the desk shows it.
type BookCard = Output {
    id: Uuid
    title: Title
}
```

```jadpo check project=telemetry-readers file=domains/desk/actions/add_book.jadpo hidden
use desk/entities { Book }
use desk/types { BookCard, Title }

/// Adds a book to the shelves.
action add_book(title: Title) -> BookCard {
    var book: Book = Book.create {
        set: {
            title: title
        }
    }
    return BookCard {
        id: book.id
        title: book.title
    }
}
```

```jadpo check project=telemetry-readers file=domains/desk/queries/books.jadpo hidden migrate=initial
use desk/entities { Book }
use desk/types { BookCard }

/// Every book, by title.
query books() -> List<BookCard> {
    from: Book
    order: [Book.title asc]
    limit: 100
}
```

With its action `add_book` and query `books`, the manifest's `roles` are:

```json
"roles": [
  {
    "role": "desk.StaffRole.admin",
    "sees": ["action add_book", "query books"]
  },
  {
    "role": "desk.StaffRole.front_desk",
    "sees": ["query books"]
  }
]
```

Each role is its enum, with its domain before it, and its value, in name
order, and `sees` lists the keys of what its holders may see, in key
order:

- **An action or a query it may run on every request.** Each create,
  read, update and delete it reaches, in its own body and through what it
  calls, is granted to the role by name, to `Access.authenticated` or to
  `Access.public`, and its line under `actions:`, when it is listed
  ([Permissions on actions](09-policy.md#permissions-on-actions)), lets
  the role in. A grant to a user field, such as `patron_id`, depends on
  the record, so it lets no role in.
- **A route that runs one it sees,** as `route GET /books`: a request's
  span is named after its route, `GET /books`, as a threshold names it.
- **Nothing that reaches a tenant's records,** since telemetry spans
  every tenant ([Tenancy](09-policy.md#tenancy)).

A product shows a holder of a role the spans whose `jadpo.identity` it
sees, the metrics naming those (`jadpo.name`, or the route's
`http.route`), and the logs of the requests whose routes it sees; what
names nothing it sees is for the product's own operators. A role held in
a record, a company's editor, sees nothing and isn't listed: telemetry
carries no record or tenant, so it would see every company's requests.
How a reader signs in to the product, and which role they hold there,
is the product's: the manifest carries no one's membership.

## Path IDs
<!-- topic: path-ids -->

Every request records the path it took through your app: the route,
each action and function it entered, and each branch taken inside them.
The compiler knows every possible path, so a path can be named by a
number rather than described. You write nothing for this.

### `path`

`path` is a number that decodes against that build's graph. It uses
Ball–Larus path numbering, which gives each path without loops through a
callable its own small integer, at little cost to record: taking a
branch adds a number the compiler worked out. A request's `path` joins
these up: its route, then, for its action and each action or function it
called, how that frame ended, the way through its body, the ways its
loops' turns took and which of its calls ran, and each call that ran in
turn. It is written in decimal, as text, since it can pass 64 bits.

`jadpo path <build> <path>` draws the route from the number alone, with
no recorded data ([`jadpo path`](14-tooling.md#jadpo-path)). Here a
lobby refuses to welcome nobody, and asks a function for its salutation:

```jadpo check project=path-ids file=domains/lobby/actions/welcome_guest.jadpo
use lobby/types { Doorbell, GuestName, Reception }
use lobby/failures { NoGuest }

/// The salutation a guest called `name` gets.
function salutation_for(name: GuestName) -> GuestName {
    if (name == "Ada Lovelace") {
        return "Welcome back"
    }
    return name
}

/// Welcomes whoever rings.
action welcome_guest(guest: Doorbell) fails NoGuest -> Reception {
    if (guest.name == "Nemo") {
        reject NoGuest
    }
    return Reception {
        salutation: salutation_for(guest.name)
    }
}
```

```jadpo check project=path-ids file=app.jadpo hidden
application {}
```

```jadpo check project=path-ids file=policy.jadpo hidden
use lobby

policy {
    actions: {
        lobby.welcome_guest: [Access.public]
    }
}
```

```jadpo check project=path-ids file=domains/lobby/types/guest_name.jadpo hidden
/// What a guest is called.
type GuestName = Text {}
```

```jadpo check project=path-ids file=domains/lobby/types/reception.jadpo hidden
use lobby/types { GuestName }

/// What a guest is told.
type Reception = Output {
    salutation: GuestName
}
```

```jadpo check project=path-ids file=domains/lobby/types/doorbell.jadpo hidden
use lobby/types { GuestName }

/// Who rang.
type Doorbell = Input {
    name: GuestName
}
```

```jadpo check project=path-ids file=domains/lobby/failures/no_guest.jadpo hidden
/// No one rang.
type NoGuest = Failure {
    kind: FailureKind.invalid_value
    message: "No one rang."
}
```

```jadpo check project=path-ids file=domains/lobby/routes/lobby.jadpo hidden
use lobby/types { Doorbell, Reception }
use lobby/actions { welcome_guest }

/// The lobby.
routes Lobby {
    prefix: /lobby

    /// Welcomes a guest.
    POST / {
        authentication: RouteAuthentication.none
        input: Doorbell
        output: Reception
        run: welcome_guest(input)
    }
}
```

In `jadpo dev`, welcoming Ada Lovelace took path `2354`, which `jadpo
trace` shows with the request, and `jadpo path` draws:

```text
$ jadpo path dev 2354
POST /lobby  path 2354 · pk_bf714e0857520468 · build dev
  route     domains/lobby/routes/lobby.jadpo:9
  action    welcome_guest           domains/lobby/actions/welcome_guest.jadpo:13
    if        :14  if (guest.name == "Nemo") {  no condition held
    function  salutation_for          domains/lobby/actions/welcome_guest.jadpo:5
      if        :6  if (name == "Ada Lovelace") {
      return    :7  return "Welcome back"
    return    :17  return Reception {
```

Each line under a frame is a choice, a call or where the frame ended,
with the line of source it took: an `if` gives the arm taken, or says no
condition held; a `match` gives its arm; a loop the ways its turns took;
a query or a write its name. A frame that stopped says where, and
nothing after it is drawn, as for the request from `Nemo`:

```text
$ jadpo path dev 86
POST /lobby  path 86 · pk_3df0b27971c13a61 · build dev
  route     domains/lobby/routes/lobby.jadpo:9
  action    welcome_guest           domains/lobby/actions/welcome_guest.jadpo:13
    if        :14  if (guest.name == "Nemo") {
    stopped   :15  reject NoGuest
```

`dev` is the build `jadpo dev` runs, its project as it is now; any other
build is a deployable's build id, which this source must make. A
deployable's request is drawn the same way against its build, and the
same way through the same code is drawn alike from either executor.

### `path_key`

`path_key` is a hash of the stable identities on the path
([Stable identity](18-records-and-manifest.md#stable-identity)), so the
same path can be compared across builds: "p95 of this path since
Tuesday's deploy". It is `pk_` and sixteen hex digits, made from the
route's key and each frame's declaration, its content and the way it
went. An edit inside a declaration changes its key, which is right,
because the path changed. A route added elsewhere changes `path`, which
counts the routes, but not `path_key`.

### Loops and recursion

A `for` body records which inner paths ran, not how many times: the set
of ways its turns took, for a body with up to 63 ways, or its first
turn's way for one with more. A call made again from the same place, in
a later turn, isn't recorded again. A recursive call records the path of
its first entry.

### Where path IDs go

Both go on the root span, as `jadpo.path` and `jadpo.path_key`, on
the request's duration metric, `http.server.request.duration`, and on
every failure and fault event, as `path` and `path_key`
([Logging](04-failures.md#logging)); `jadpo trace` shows them. A path ID
says which way a request went, not how long it took or what it carried.
Timings, the request and the response come from the trace
([The request timeline in `jadpo dev`](17-debugging-and-review.md#the-request-timeline-in-jadpo-dev)).

Since the duration is measured by path, each way through your code has
its own series, so a flag's values, which take different ways, are
measured apart: the p95 of the new checkout's path beside the old one's,
each drawn by `jadpo path` with the flag's line. The compiler knows
every path, so the series can't grow without bound, and `jadpo metrics
--path` adds up one path's in development
([Traces, metrics and logs in development](17-debugging-and-review.md#traces-metrics-and-logs-in-development)).

Two failures at the same line reached from different routes keep
different paths. A path also shows the branches that ran and finished
before the failure, which a stack no longer holds. `detail:`'s
`Trace.new_paths` and `samples:` count paths by `path_key`
([Telemetry](#telemetry)).

A request a route answers carries both, and so does a webhook's. A
webhook's route isn't one your app declares, so its places come after
the routes: one for each connection receiving webhooks, for the requests
the runtime answers with none of your code, which is every one but a
reply's, and then one for each action its `replies:` names, whose frame
the path draws as a route's action's
([Webhooks that need a reply](11-integrations.md#webhooks-that-need-a-reply)).
A request no route takes, a `404` or a health check, carries neither.

## Monitoring
<!-- topic: monitoring-thresholds -->

A threshold says when something your app does is too slow, too frequent
or failing too often, such as a route's p95 duration. You declare
thresholds in your app's source, in a monitoring file for each domain, so
they are reviewed with the code and versioned with each build rather
than configured in a monitoring tool.

`jadpo check` holds each threshold to what it watches and writes rules for
your monitoring tool. Nothing sends those metrics yet, since `telemetry:`
isn't built ([Telemetry](#telemetry)), so a threshold today is checked, reviewed
and turned into rules, and doesn't yet raise an alert by itself.

### Writing a threshold

A domain's thresholds are its `thresholds { }`, in
`domains/<domain>/monitoring.jadpo`. Each is `name: { }` giving one
thing it watches and its limits, and its `///` line, what it protects,
is the summary of the alerts made from it. Here one threshold holds an action's
p99 to 50 ms.

This builds on a project from [`jadpo new`](14-tooling.md#jadpo-new), which has
a `hello` domain with an action called `greet` and a route, `POST /hello`, that
runs it. Add this one file. `thresholds { }`, `watches:` and `p99:` are built
into Jadpo. `greeting` is your name for the threshold, and the `use` line
imports `jadpo new`'s `greet`.

`domains/hello/monitoring.jadpo`:

```jadpo check project=monitoring-first file=domains/hello/monitoring.jadpo new
use hello/actions { greet }

thresholds {
    /// Working out a greeting stays quick.
    greeting: {
        watches: greet
        p99: 50ms
    }
}
```

A threshold can watch a route instead, and hold it to several limits at once.
This one watches the `POST /hello` route.

`domains/hello/monitoring.jadpo`, with `greeting_route` new:

```jadpo check project=monitoring-thresholds file=domains/hello/monitoring.jadpo new
use hello/actions { greet }

thresholds {
    /// A visitor is greeted quickly.
    greeting_route: {
        route: {
            method: HttpMethod.post
            path: "/hello"
        }
        duration: 800ms
        queries: 2
        p95: 300ms
        server_failures: 1%
        within: 5m
    }

    /// Working out a greeting stays quick.
    greeting: {
        watches: greet
        p99: 50ms
    }
}
```

What it watches is in its own domain:

- `route:` names a route by its `method:` and its path as `jadpo
  routes` prints it, placeholders by name, as a route test names one;
- `watches:` names an action, query, schedule or subscriber, imported
  like any name the file uses. Their names are unique across the
  project, so the name says which.

Its limits, each an upper bound:

| Limit | Kind | Watches | Value |
|---|---|---|---|
| `duration:` | Per request | Anything | The longest one request or run may take; a route's is shorter than its `deadline:` |
| `queries:` | Per request | All but a query | The most queries one may run |
| `p50:`, `p90:`, `p95:`, `p99:` | Across requests | Anything | That share of the requests within `within:` takes at most this long |
| `server_failures:` | Across requests | Anything | The share within `within:` that may end in a fault or a failure of a kind answered with a 5xx: `unavailable`, `timed_out`, `outcome_unknown`, `misconfigured` or `internal_fault`; never one a client caused |
| `oldest_waiting:` | Across requests | A subscriber | The age its oldest waiting delivery may reach |

`within:` is the window the across-request limits are judged over, a
whole number of minutes, hours or a day from `1m` to `1d`, and `5m`
when left out. A percentile is no shorter than a lower one beside it,
and `server_failures:` is above `0%` and below `100%`. A threshold that
names nothing in its domain is
[`threshold.subject_unknown`](../errors/threshold.subject_unknown.md);
any other mistake in one, such as a limit that doesn't apply to what it
watches, is
[`threshold.declaration_invalid`](../errors/threshold.declaration_invalid.md).
A [`jadpo domain split`](14-tooling.md#jadpo-domain) that moves what a
threshold watches takes the threshold with it, to the new domain's
monitoring file, and an acceptance reads it there as kept.

### Thresholds per request

These judge one request: its duration and its number of queries. They are
checked and kept in the runtime's plan. With `telemetry:`, the runtime keeps
each request's spans in memory until the request ends, then sends:

- the full trace when a threshold was crossed, the request failed or
  faulted, or its path is new to this process;
- otherwise metrics only, plus one sample trace for each path each
  minute, so there is always a normal request to compare a bad one with.

`telemetry: { detail: }` sets both ([Telemetry](#telemetry)):
`full_traces:` names the first list and `samples:` the second.

A process that crashes loses the requests it hasn't sent yet. This keeps the volume low without losing
anything structural: the compiler knows every path, so the number of
per-path metrics can't grow without bound.

### Thresholds across requests

These judge many requests together: a p95 over a window, an error rate,
the oldest waiting delivery. One instance can't judge them for a fleet,
so `jadpo check` writes rules for your monitoring tool into
`build/monitoring/`: `prometheus.yaml` and `openslo.yaml`. The build manifest
carries the same thresholds, so a tool that reads it needs no generated rules.
You load the files into your tool yourself. They are generated, so a change
belongs in the thresholds, not in the file.

The `p99:` above becomes this rule in `build/monitoring/prometheus.yaml`:

```yaml
- alert: hello_greeting_p99
  expr: "histogram_quantile(0.99, sum by (le) (rate(jadpo_run_duration_seconds_bucket{jadpo_kind=\"action\", jadpo_name=\"hello.greet\"}[5m]))) > 0.05"
  labels:
    jadpo_threshold: "hello.greeting.p99"
  annotations:
    summary: "Working out a greeting stays quick."
    description: "hello.greet p99 above 50ms within 5m"
```

A disk store's `free_space_floor:` ([The disk driver](#the-disk-driver))
is one of these too: the rules raise an alert when the store's disk has
less free than its floor, as puts start answering `storage_full`.

### Setting and changing them

- **Loosening needs a person.** Raising or removing a threshold is how
  an agent would silence an alert, so it needs an
  [acceptance](18-records-and-manifest.md#acceptances) and appears in
  the approval report. Tightening one doesn't. `jadpo check` compares
  each threshold with the one of the same name on the before side, read
  from git: a limit raised, or a longer `within:`, is
  `planning.todo_list.p95: ThresholdChange.raised`; a limit gone is
  `ThresholdChange.removed` on the limit, and a threshold gone, or
  watching something else, on the threshold, `planning.todo_list`; a
  disk store's floor lowered is `uploads.free_space_floor:
  ThresholdChange.lowered`. A new threshold, a lower limit and a higher
  floor need nothing.
- **Per build.** Thresholds belong to a build.
- **Where `queries:` starts.** The query report, `build/report/queries.md`
  ([The `build/` folder](14-tooling.md#the-build-folder)), gives each
  route, action, schedule and subscriber the most queries one request or
  run of it sends. Where no threshold watching it sets `queries:`, it says
  start at `queries: 2`; where one does, it names the threshold, and says
  when the limit is below what the code can send. It writes nothing into
  your monitoring file: a threshold is only what you write.

Each request's duration is measured by the path it took, so each flag
value's way through the code has its own series ([Where path IDs
go](#where-path-ids-go)).

Not built yet: starting values worked out from production, and an agent
proposing changes from production's values through `jadpo`'s `--json`
commands.

## Email
<!-- topic: email -->

[Send an email](../guides/12-send-an-email.md) does the whole job, start to finish.

Most apps send a handful of emails: confirm your address, an invoice, a
welcome. Each is a type, `type X = EmailMessage`, whose fields are the
values its text uses. It lives in its domain's `emails/` folder, beside a
template named after it, and an action sends it by emitting it.

Here is the smallest one: a plain-text welcome, in one language, sent when
someone signs up. `EmailMessage`, `Email`, `Locale`, `Driver.smtp` and `emit` are
built into Jadpo. Everything else is your app's, shown here, and each `use` line
imports from another file of it.

The email's type, `domains/accounts/emails/welcome_email.jadpo`:

```jadpo check project=email-first file=domains/accounts/emails/welcome_email.jadpo
/// Sent once a user has signed up.
type WelcomeEmail = EmailMessage {
    display_name: Text
}
```

Its text, `domains/accounts/emails/welcome_email.txt`:

```jadpo check project=email-first file=domains/accounts/emails/welcome_email.txt
Hello {{ display_name }}, thanks for signing up.
```

Its subject line is its entry in the domain's language file, with its fields as
placeholders ([Email subjects](10-configuration-and-time.md#email-subjects)).

`domains/accounts/translations/en_gb.jadpo`:

```jadpo check project=email-first file=domains/accounts/translations/en_gb.jadpo
translations {
    welcome_email: "Welcome, {display_name}"
}
```

The record the action keeps, `domains/accounts/entities/user.jadpo`:

```jadpo check project=email-first file=domains/accounts/entities/user.jadpo
/// Someone with an account.
entity User {
    id: Uuid
    email: Email
    display_name: Text {
        min_length: 1
        max_length: 80
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

The action, `domains/accounts/actions/sign_up.jadpo`, emits the email, which goes
once the action commits ([Sending](#sending)):

```jadpo check project=email-first file=domains/accounts/actions/sign_up.jadpo
use accounts/entities { User }
use accounts/emails { WelcomeEmail }

/// Signs someone up, and welcomes them once it is done.
action sign_up(email: User.email, display_name: User.display_name) -> User {
    var user: User = User.create {
        set: {
            email: email
            display_name: display_name
        }
    }
    emit WelcomeEmail {
        to: user.email
        locale: Locale.en_gb
        display_name: user.display_name
    }
    return user
}
```

`app.jadpo` says how mail leaves, here over SMTP, and which languages the app
has:

```jadpo check project=email-first file=app.jadpo
application {
    connections: {
        mail: {
            driver: Driver.smtp
            host: config.smtp_host
        }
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

```jadpo check project=email-first file=config.jadpo
config {
    mail_sender: Email {
        default: "hello@notes.example"
    }
    smtp_host: Hostname
}
```

A test catches the mail instead of sending it, and reads it from `email.sent`.

`domains/accounts/actions/sign_up.test.jadpo`:

```jadpo check project=email-first file=domains/accounts/actions/sign_up.test.jadpo migrate=initial
use accounts/entities { User }

test "signing up sends a welcome" {
    var user: User = sign_up("ada@notes.example", "Ada")
    assert user.display_name == "Ada"
    var sent: List<SentEmail> = email.sent
    assert list.any(sent, item -> item.to == "ada@notes.example" and item.subject == "Welcome, Ada")
}
```

On a first run, `jadpo migrate new initial` writes the migration and `jadpo
records update` the records, as `jadpo check`'s `next:` lines say. Commit what
they write.

### HTML, a link and translated words

This adds three things to the email above: a `sign_in_link` field, an `.html`
template beside the `.txt`, and words from the domain's translations
([Translations as messages](10-configuration-and-time.md#translations-as-messages)).
A template calls `{{ translations.<domain>.<message>(...) }}`, which
takes the email's locale, and the compiler checks every call and
placeholder against the message types and the email's fields.

`User` and `app.jadpo` stay as they are. `config.jadpo` gains one
setting, `app_url: Url`, for the link.

`domains/accounts/emails/welcome_email.jadpo`, with `sign_in_link` new:

```jadpo check project=email-welcome file=domains/accounts/emails/welcome_email.jadpo
/// Sent once a user has signed up.
type WelcomeEmail = EmailMessage {
    display_name: Text
    sign_in_link: Url
}
```

```jadpo check project=email-welcome file=app.jadpo hidden
application {
    connections: {
        mail: {
            driver: Driver.smtp
            host: config.smtp_host
        }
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

```jadpo check project=email-welcome file=config.jadpo hidden
config {
    app_url: Url {
        default: "https://notes.example"
    }
    mail_sender: Email {
        default: "hello@notes.example"
    }
    smtp_host: Hostname
}
```

```jadpo check project=email-welcome file=domains/accounts/entities/user.jadpo hidden
/// Someone with an account.
entity User {
    id: Uuid
    email: Email
    display_name: Text {
        min_length: 1
        max_length: 80
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

Each thing a template says is one of the domain's messages, a type of your app.

`domains/accounts/translations/welcome_heading.jadpo`:

```jadpo check project=email-welcome file=domains/accounts/translations/welcome_heading.jadpo
/// The heading of the welcome email.
type WelcomeHeading = Message {
    name: Text
}
```

`domains/accounts/translations/sign_in.jadpo`:

```jadpo check project=email-welcome file=domains/accounts/translations/sign_in.jadpo
/// The welcome email's link to sign in.
type SignIn = Message {}
```

The domain's language file words them, with `welcome_email` still the subject
line.

`domains/accounts/translations/en_gb.jadpo`:

```jadpo check project=email-welcome file=domains/accounts/translations/en_gb.jadpo
translations {
    sign_in: "Sign in"
    welcome_email: "Welcome, {display_name}"  // the subject line
    welcome_heading: "Welcome, {name}"
}
```

`domains/accounts/emails/welcome_email.html`, beside the type:

```jadpo check project=email-welcome file=domains/accounts/emails/welcome_email.html
<html dir="{{ locale.direction }}">
<h1>{{ translations.accounts.welcome_heading(name: display_name) }}</h1>
<a href="{{ sign_in_link }}">{{ translations.accounts.sign_in() }}</a>
</html>
```

`domains/accounts/emails/welcome_email.txt`, replaced:

```jadpo check project=email-welcome file=domains/accounts/emails/welcome_email.txt
{{ translations.accounts.welcome_heading(name: display_name) }}

{{ translations.accounts.sign_in() }}: {{ sign_in_link }}
```

### Sending

You send an email by emitting it. It goes after the action commits, and
is retried like any delivery
([Delivery: at least once, safe to repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)),
so a sign-up that is rolled back never sends a welcome. Every
`EmailMessage` has `to:` and `locale:`.

`domains/accounts/actions/sign_up.jadpo`, with `sign_in_link` new:

```jadpo check project=email-welcome file=domains/accounts/actions/sign_up.jadpo
use accounts/entities { User }
use accounts/emails { WelcomeEmail }

/// Signs someone up, and welcomes them once it is done.
action sign_up(email: User.email, display_name: User.display_name) -> User {
    var user: User = User.create {
        set: {
            email: email
            display_name: display_name
        }
    }
    emit WelcomeEmail {
        to: user.email
        locale: Locale.en_gb
        display_name: user.display_name
        sign_in_link: config.app_url
    }
    return user
}
```

The email is rendered whole when it is sent. Each template is run with
the email's fields and wrapped in the shared layout
([Built-in emails](#built-in-emails), level 3), the subject is worded in
the email's locale, and each `File` field is read from its store as an
attachment. The connection is handed that message, and the delivery's
record alone says it went.

### Email in tests

Tests catch mail instead of sending it. `jadpo test` catches every
email, rendered whole once its action commits, so a template that can't
be rendered fails the test. A test reads what it has sent so far as
`email.sent`, a `List<SentEmail>`. Each has its `to`, `from`, `subject`,
`html` and `text` (`none` without that template), every link in it
(`links`), its attachments' file names (`attachments`), the sign-in
email's token and code (`sign_in_token`, `sign_in_code`), the privacy
address check's token (`privacy_token`) and a bulk email's unsubscribe
token (`unsubscribe_token`, [Bulk mail](#bulk-mail)). Only a test
can read `email.sent` (`email.sent_context`). The mail is caught whole
whichever connection `email:` names, a mail package's included.

This test signs someone up and checks the welcome email.

`domains/accounts/actions/sign_up.test.jadpo`:

```jadpo check project=email-welcome file=domains/accounts/actions/sign_up.test.jadpo migrate=initial
use accounts/entities { User }

test "signing up welcomes the new user, with a link to sign in" {
    var user: User = sign_up("ada@notes.example", "Ada")
    assert user.display_name == "Ada"
    var sent: List<SentEmail> = email.sent
    assert list.count(sent) == 1
    assert list.any(sent, item -> item.to == "ada@notes.example" and item.subject == "Welcome, Ada")
    assert list.all(sent, item -> list.contains(item.links, "https://notes.example"))
}
```

### Where it goes: `email:`

Mail goes through the `email` capability
([Capabilities](11-integrations.md#capabilities)).
`email: { connection: postmark  from: config.mail_sender }` in
`application { }` names a connection, and every email goes through it,
your app's and Jadpo's own ([Built-in emails](#built-in-emails)).

- **SMTP** is a built-in driver, `driver: Driver.smtp`
  ([The SMTP driver](#the-smtp-driver)). On Cloudflare Workers it uses
  port 587, since Workers blocks port 25.
- **A mail package** is the other way. Resend's is
  [one of Jadpo's own](11-integrations.md#jadpos-own-packages), installed with
  `jadpo package add @jadpo/resend`, and for another mail service you write one.

The `EmailMessage` types, the translations and `emit` are the same
whichever you choose, so changing provider changes only `app.jadpo`.

### Email in development: the dev inbox

`jadpo dev` catches every email in a local inbox, so nothing leaves your
machine ([The dev inbox and the health score](#the-dev-inbox-and-the-health-score)).
You open it in the browser, on a page `jadpo dev` serves beside the app.
Each mail is shown as HTML and as text, in its locale, with its links
working: a magic link opens the frontend's page, which signs in locally.
Each mail also names the trace of the request that sent it.

An agent uses the same inbox from the command line, with
`jadpo email list`, `jadpo email show <id> --json`,
`jadpo email links <id>` and `jadpo email open <id> <link>`, so it can
follow a sign-up or a privacy request from start to finish.
`jadpo email clear` empties the inbox.

### Templates

An email has an `.html` template, a `.txt` one or both, named after its
type. An email with neither is `email.template_missing`, and so is a
template that no email type is named after.

Inside `{{ }}` a template writes Jadpo's own expressions:

- its email's fields, `to` and `locale` among them;
- `{{ if (...) }} ... {{ else if (...) }} ... {{ else }} ... {{ end }}`
  on a `Bool`;
- `{{ for item in list }} ... {{ end }}`;
- translations and `text.format`, both written in the email's locale
  without a `locale:`;
- `{{ locale.direction }}`, the locale's text direction in Jadpo's
  wording, `ltr` or `rtl`, for a `dir=` attribute.

### What a template may not do

Templates are strict. Each of these is a compile error:

- a name that isn't a field of the email's type;
- a message that doesn't exist, or a placeholder that is missing or of
  the wrong type;
- a partial that doesn't exist or is given the wrong fields;
- `if` on something that isn't a `Bool`, and `for` over something that
  isn't a list;
- any call other than translations and formatting, and arithmetic or
  building a value (`email.template_not_allowed`).

A field that no template reads, and no wording of the subject writes, is
`email.field_unused`. It is a judgement call, so a `decline` line above
the field answers it
([Keeping code as it is, with a reason](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).

### What a template writes out

Only text and numbers are written out, in templates as in placeholders.
`{{ value }}` takes `Text`, `PresentationText`, `Int` or `Decimal`, with
numbers written the locale's way, or an enum whose values have wording
([Enums with wording](10-configuration-and-time.md#enums-with-wording)).
Writing anything else out is a compile error that says how to format it
(`email.template_value_invalid`):

- an `Instant` or `Money`, with `text.format`
  ([What every standard type can do](19-standard-library.md#what-every-standard-type-can-do));
- a `Bool`, as a condition for `if`;
- a list, walked with `for`;
- an object, by writing its fields one by one;
- an enum without wording, by adding wording.

Values are escaped. HTML goes in unescaped only as the safe-HTML type
`Html` ([Text formats](19-standard-library.md#text-formats)), which is
safe because of how it is built.

### Partials: pieces several emails share

A partial is a piece several emails share, such as a button or a
signature. You declare it as `type Name = EmailPartial { ... }`, with its
`.html` and `.txt` beside it as an email's are:

- in `shared/emails/`, where every domain's emails may include it;
- or in a domain's own `emails/`, where only that domain's emails may.

A template includes one as `{{ include name(field: value, ...) }}`,
giving each of its fields once, by name. An HTML template includes the
partial's `.html`, and a text one its `.txt`. The partial is written in
the locale of the template that includes it, which it gets as its
`locale`. Its templates follow the same strict rules, and may include
other partials, but never lead back to themselves. A partial that
doesn't exist, can't be reached, lacks the template it is included from,
or is given the wrong fields is `email.partial_invalid`.

Here is a button for the welcome email above, whose other files stay as they
are.

`shared/emails/button.jadpo`:

```jadpo check project=email-button file=shared/emails/button.jadpo
/// A link set as a button, in every email that asks the reader to act.
type Button = EmailPartial {
    label: PresentationText
    url: Url
}
```

`shared/emails/button.html`:

```jadpo check project=email-button file=shared/emails/button.html
<a href="{{ url }}" style="display:inline-block;padding:12px 24px;background-color:#1f2937;color:#ffffff;text-decoration:none;">{{ label }}</a>
```

`shared/emails/button.txt`:

```jadpo check project=email-button file=shared/emails/button.txt
{{ label }}: {{ url }}
```

`domains/accounts/emails/welcome_email.html`, with its link replaced by the
button:

```jadpo check project=email-button file=domains/accounts/emails/welcome_email.html
<html dir="{{ locale.direction }}">
<h1>{{ translations.accounts.welcome_heading(name: display_name) }}</h1>
{{ include button(label: translations.accounts.sign_in(), url: sign_in_link) }}
</html>
```

`domains/accounts/emails/welcome_email.txt`, the same:

```jadpo check project=email-button file=domains/accounts/emails/welcome_email.txt
{{ translations.accounts.welcome_heading(name: display_name) }}

{{ include button(label: translations.accounts.sign_in(), url: sign_in_link) }}
```

```jadpo check project=email-button file=app.jadpo hidden
application {
    connections: {
        mail: {
            driver: Driver.smtp
            host: config.smtp_host
        }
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

```jadpo check project=email-button file=config.jadpo hidden
config {
    mail_sender: Email {
        default: "hello@notes.example"
    }
    smtp_host: Hostname
}
```

```jadpo check project=email-button file=domains/accounts/emails/welcome_email.jadpo hidden
type WelcomeEmail = EmailMessage {
    display_name: Text
    sign_in_link: Url
}
```

```jadpo check project=email-button file=domains/accounts/translations/welcome_heading.jadpo hidden
type WelcomeHeading = Message {
    name: Text
}
```

```jadpo check project=email-button file=domains/accounts/translations/sign_in.jadpo hidden
type SignIn = Message {}
```

```jadpo check project=email-button file=domains/accounts/translations/en_gb.jadpo hidden
translations {
    sign_in: "Sign in"
    welcome_email: "Welcome, {display_name}"
    welcome_heading: "Welcome, {name}"
}
```

### Attachments

A `File` field on an `EmailMessage` is an attachment, and `File?` is one
when it holds a file. It is read from
its store when the email is sent, and checked against the size limit the
mail package declares. Through a mail package, each `File` field needs a
`max_size:`, and an email whose fields' sizes add up to more than the
package's `limits: { attachments: }` is `email.attachment_limit`. A
provider that can't send attachments can still be an ordinary package,
but can't be the `email:` connection.

An attachment goes out under the file's own name. A file with no name, as
every file `store.put` makes is, is named from the email's field and the
file's type: `invoice: File` holding a PDF goes out as `invoice.pdf`. A
`FileType.json_lines` file ends in `.jsonl`. No part of the file's key goes
out.

A field may send several: a `List<File>` or a `Set<File>` attaches each
file it holds, in order, and a `Map` its values, in the order of their keys;
a list of lists, all of them. A file with no name of its own in such a field
is named from the field, its place counted from 1 and its type: `sheets:
List<File>` holding two CSV files sends `sheets-1.csv` and `sheets-2.csv`.

A `FileContents`, the bytes `store.read` gives, is attached too, and so is
each in a list of them. It has no name or type of its own, so it is named
from the field and typed by what its first bytes say: a PDF's bytes in
`terms` go out as `terms.pdf`, and bytes that say nothing as
`application/octet-stream`, named `terms`. It is kept in the outbox until
the email is sent, as Base64 in its JSON as an event's field is, so `emit`
faults on an email whose JSON is over 64 KB
([`store.read(file)`](#storereadfile)).

A file on a partial, which sends nothing of its own, is
`toolchain.not_built_yet`, since it would compile and never be sent. So is
a file an email's field holds another way, such as a map's key or a field
named through another type. An object or an `ExportSummary` on an email is
read for its other fields, and a file it holds isn't attached.

### The mail health score

Every mail in the dev inbox, and `jadpo email show <id>`, shows what
Jadpo's own checks found and how to fix each problem: no plain-text
part, content that is only images, broken HTML, links that aren't
absolute HTTPS, link shorteners, a subject in capitals, more than
102 KB, where Gmail clips a mail, and bulk mail without a working one-click
unsubscribe. `jadpo check` reports templates that would fail as
[`email.health_problem`](../errors/email.health_problem.md), an error
you can decline
([Keeping code as it is, with a reason](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).
When SpamAssassin is installed, its open rules are added
([SpamAssassin in the health score](#spamassassin-in-the-health-score)).
`jadpo email check-domain` compares the sending domain's SPF, DKIM and
DMARC records with what the mail connection needs.

The score is an early indication, not a guarantee, and every screen that
shows one says so. It can't predict whether Gmail, Outlook or any other
provider puts a mail in the inbox, because they use their own filters
and the sender's history, which change constantly. A clean score means
the common mistakes are absent, nothing more, so don't rely on it.
Testing where mail really lands needs seed-account services outside
Jadpo.

### What belongs to the mail package

Everything specific to one provider is the package's own:

- Per-send values, such as Postmark's message streams or SES
  configuration sets, are typed settings on the connection.
- Hosted templates with variables
  (`postmark.email.send_with_template(...)`), suppression lists and a
  provider's own campaign sends are the package's operations. Bulk mail
  your app sends itself is [Bulk mail](#bulk-mail). You call them from an
  action or subscriber in a domain the connection lists. One connection
  serves both: `email:` uses it, and the listed domains call it. Mail
  sent from a hosted template gets no dev inbox entry, no health score
  and no automatic template check, though your app can add a contract
  case.
- Bounces and complaints are the package's own webhook events, which you
  subscribe to like any package event. There are no standard
  `EmailBounced` and `EmailComplained` events, so moving to another
  provider means rewriting the bounce subscribers.

### A send whose outcome is unknown

Postmark, SES, SendGrid and Mailgun take no idempotency key, so a send
that may or may not have gone out can't safely be repeated. Such a send
is parked for an operator and never resent blindly, since a duplicate
receipt isn't harmless
([Retries and giving up](12-jobs-and-events.md#retries-and-giving-up)).
`jadpo deliveries resolve` settles one once the provider shows whether it
went.

### Email and personal data

The personal-data report lists the mail connection as receiving every
marked field a mail carries. A mail package that declares an `erasure:`
operation is called when a person is erased
([Erasure at providers](15-personal-data.md#erasure-at-providers)).

An email's field may have a `retention:` of its own, `since:` naming one
of the email's `Instant` fields. Once its time is up the value is
replaced with `none` in the email's outbox row, which still says the
email was sent or is waiting, so a send after that renders without it
([On an event's or an email's field](15-personal-data.md#on-an-events-or-an-emails-field)).

## The SMTP driver
<!-- topic: the-smtp-driver -->

The SMTP driver sends your app's email through a mail server you name. A
connection with `driver: Driver.smtp` gives:

- `host:`, the server's name, written out or read from a setting built
  on `Text`;
- `port:`, which is 587 when you leave it out: the submission port,
  which Cloudflare Workers allows;
- `credential: { username: password: }`, each read from a setting, the
  password from a secret one.

A mistake in any of them is `connection.key_invalid`,
`connection.key_missing` or `connection.value_invalid`
([Connecting in `app.jadpo`](11-integrations.md#connecting-in-appjadpo)).

```jadpo check project=email-smtp file=app.jadpo
application {
    connections: {
        mail: {
            driver: Driver.smtp
            host: config.smtp_host
            port: 587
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

```jadpo check project=email-smtp file=config.jadpo hidden
config {
    mail_sender: Email
    smtp_host: Hostname
    smtp_password: Text {
        secret: true
    }
    smtp_username: Text
}
```

### TLS

The driver always uses TLS, except to a server on the same machine. It
upgrades the connection with `STARTTLS`, or speaks TLS from the start on
port 465, and checks the server's certificate and name. Anywhere else, a
server that offers no TLS, or whose certificate fails the check, makes
the send `misconfigured`, so a credential never goes in the clear.

A server on the same machine (`localhost`, `127.0.0.1`, `::1`) is spoken
to without `STARTTLS`, whether it offers it or not, as a database there
is ([PostgreSQL over TLS](05-data.md#postgresql-over-tls)). A stock
Postfix offers `STARTTLS` with a self-signed certificate that no check
passes.

### The message it writes

Lines end in CRLF and every part is in base64. The text and the HTML go
as `multipart/alternative`, with attachments beside them in
`multipart/mixed`. A subject that isn't plain ASCII is written as RFC
2047 encoded words, and `Date:` comes from the host's clock. The server
adds the `Message-ID:`, as RFC 6409 says a submission server does.

### When a send goes wrong

The driver classifies what happened as every driver does
([How every outside call is made safe](#how-every-outside-call-is-made-safe)):

- A server that can't be reached, refuses for now (`4xx`), or drops the
  connection before the end of the message went out surely took nothing,
  so the delivery is retried.
- Once the end of the message went out, no answer may still mean the
  message was taken. SMTP takes no idempotency key, so the delivery is
  parked as `outcome_unknown`.
- A recipient refused for good (`5xx`) fails as `recipient_rejected`, and
  a refused message as `message_rejected`.
- A refused credential or sender is `misconfigured`.

## Bulk mail
<!-- topic: bulk-mail -->

Most of an app's mail is transactional: it tells one person about their own
account, order or request, and they need it whether or not they want
newsletters. Bulk mail is the same news sent to many people: a newsletter,
an announcement, a product update. Mail providers treat the two apart, and
so does Jadpo:

- A bulk email is `type X = BulkEmailMessage { ... }`. Everything this page
  says of an email holds for it: its folder, its templates, its subject and
  `emit`.
- It goes through a connection of its own, which `email: { bulk: }` names,
  so complaints about a newsletter never hold up a sign-in link.
- It carries a one-click unsubscribe, and it isn't sent to an address that
  used one.

Jadpo's own emails, the sign-in and privacy emails, are always
transactional, and so is your own version of one
([Built-in emails](#built-in-emails), level 4).

### Sending a newsletter

Here members of a notes app say whether they want the monthly news, and an
action sends it to each one who does. The email is declared on
`BulkEmailMessage`.

`domains/notes/emails/news_issue.jadpo`:

```jadpo check project=email-bulk file=domains/notes/emails/news_issue.jadpo
use notes/types { Headline }

/// This month's news, sent to every member who asked for it.
type NewsIssue = BulkEmailMessage {
    headline: Headline
}
```

Each of its templates writes `{{ unsubscribe_link }}`, a `Url` every bulk
email's templates are given beside its fields.

`domains/notes/emails/news_issue.html`:

```jadpo check project=email-bulk file=domains/notes/emails/news_issue.html
<h1>{{ headline }}</h1>
<p><a href="{{ unsubscribe_link }}">Unsubscribe</a></p>
```

`domains/notes/emails/news_issue.txt`:

```jadpo check project=email-bulk file=domains/notes/emails/news_issue.txt
{{ headline }}

Unsubscribe: {{ unsubscribe_link }}
```

```jadpo check project=email-bulk file=domains/notes/translations/en_gb.jadpo hidden
translations {
    news_issue: "News from Notes"
}
```

```jadpo check project=email-bulk file=domains/notes/types/headline.jadpo hidden
type Headline = Text {
    min_length: 1
    max_length: 120
}
```

```jadpo check project=email-bulk file=domains/notes/failures/already_a_member.jadpo hidden
/// Someone joined with this address before.
type AlreadyAMember = Failure {
    kind: FailureKind.conflict
}
```

Whether someone asked for bulk mail is your app's own data, as consent is
([What this does not cover](15-personal-data.md#what-this-does-not-cover)).
Here it is a field on the member, and the query that picks the readers
honours it.

`domains/notes/entities/member.jadpo`:

```jadpo check project=email-bulk file=domains/notes/entities/member.jadpo
/// Someone who reads the notes, and whether they asked for the news.
entity Member {
    id: Uuid
    email: Email {
        unique: true
    }
    wants_news: Bool

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
    }
}
```

`domains/notes/queries/news_readers.jadpo`:

```jadpo check project=email-bulk file=domains/notes/queries/news_readers.jadpo
use notes/entities { Member }

/// Every member who asked for the news.
query news_readers() -> List<Member> {
    from: Member
    where: Member.wants_news == true
    order: [Member.email asc]
    limit: every
}
```

```jadpo check project=email-bulk file=domains/notes/actions/become_member.jadpo hidden
use notes/entities { Member }
use notes/failures { AlreadyAMember }

/// Makes a member, who may ask for the news.
action become_member(
    email: Member.email,
    wants_news: Member.wants_news
) fails AlreadyAMember -> Member {
    return attempt Member.create {
        set: {
            email: email
            wants_news: wants_news
        }
        conflict: {
            Member.email: AlreadyAMember
        }
    }
}
```

The action emits one email for each reader. Each goes once the action
commits, as any email does ([Sending](#sending)).

`domains/notes/actions/send_news.jadpo`:

```jadpo check project=email-bulk file=domains/notes/actions/send_news.jadpo
use notes/types { Headline }
use notes/queries { news_readers }
use notes/emails { NewsIssue }

/// Sends this month's news to every member who asked for it.
action send_news(headline: Headline) -> Unit {
    for reader in news_readers() {
        emit NewsIssue {
            to: reader.email
            locale: Locale.en_gb
            headline: headline
        }
    }
}
```

`app.jadpo` names a second connection for bulk mail, and the `SigningKey`
setting its unsubscribe links are signed with:

```jadpo check project=email-bulk file=app.jadpo
use notes/entities { Member }

application {
    display_name: "Notes"
    connections: {
        mail: {
            driver: Driver.smtp
            host: config.smtp_host
        }
        news: {
            driver: Driver.smtp
            host: config.news_host
        }
    }
    email: {
        connection: mail
        from: config.mail_sender
        bulk: {
            connection: news
            from: config.news_sender
            signing_key: config.unsubscribe_key
        }
    }
    events: {
        store: main
    }
}

principal {
    user: {
        subject: Member.email
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=email-bulk file=config.jadpo
config {
    mail_sender: Email {
        default: "hello@notes.example"
    }
    news_host: Hostname {
        default: "localhost"
    }
    news_sender: Email {
        default: "news@notes.example"
    }
    site: Url {
        default: "https://notes.example"
    }
    smtp_host: Hostname {
        default: "localhost"
    }
    unsubscribe_key: SigningKey
}
```

The links point at the browser session's `origin:`, as the privacy links do
([Data requests](15-personal-data.md#data-requests)).

`authentication.jadpo`:

```jadpo check project=email-bulk file=authentication.jadpo
authentication {
    browser_session: {
        cookie: "notes_session"
        origin: config.site
    }
}
```

```jadpo check project=email-bulk file=api/main.jadpo_record hidden
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

api main
    authentication browser_session

POST /email/unsubscribe
    generated unsubscribe
    authentication none
    input EmailUnsubscribe (body)
    status 204
```

A test reads the news it sent from `email.sent`, and unsubscribes with the
token each one carries, `unsubscribe_token`, as a mail reader's one-click
unsubscribe would. The next issue isn't sent to that reader.

`domains/notes/actions/send_news.test.jadpo`:

```jadpo check project=email-bulk file=domains/notes/actions/send_news.test.jadpo migrate=initial
use notes/entities { Member }
use notes/actions { become_member }

test "the news goes to each reader who asked, with a way to stop it" {
    var ada: Member = attempt become_member("ada@notes.example", true)
    var bob: Member = attempt become_member("bob@notes.example", false)
    assert bob.wants_news == false
    send_news("Notes can be shared")
    var sent: List<SentEmail> = email.sent
    assert list.count(sent) == 1
    assert list.all(sent, item -> item.to == ada.email and item.from == "news@notes.example")
    assert list.all(sent, item -> item.unsubscribe_token != none)
}

test "a reader who unsubscribes gets no more news" {
    var ada: Member = attempt become_member("ada@notes.example", true)
    send_news("Notes can be shared")
    match list.first(email.sent) {
        none -> {
            assert list.count(email.sent) == 1
        }
        some(sent) -> {
            assert sent.to == ada.email
            var opted_out: Response = request {
                method: HttpMethod.post
                path: "/email/unsubscribe"
                input: EmailUnsubscribe {
                    token: sent.unsubscribe_token
                }
            }
            assert opted_out.status == 204
        }
    }
    send_news("Notes in folders")
    assert list.count(email.sent) == 1
}

test "a link this app didn't send is refused" {
    var opted_out: Response = request {
        method: HttpMethod.post
        path: "/email/unsubscribe"
        input: EmailUnsubscribe {
            token: "AAAA"
        }
    }
    assert opted_out.status == 404
    assert opted_out.code == "unsubscribe_link_invalid"
}
```

### `bulk:`

`email: { bulk: }` in `application { }` says how bulk mail is sent:

| Setting | Required | What it is |
|---|---|---|
| `connection:` | Yes | The connection bulk mail goes through: one with `driver: Driver.smtp`, or a mail package's that can send the unsubscribe headers ([Through a mail package](#through-a-mail-package)). It can't be the one `email: { connection: }` names. |
| `signing_key:` | Yes | A `SigningKey` setting, which signs each unsubscribe link. Its `_PREVIOUS` value still checks a link while the key is rotated ([Signing keys](10-configuration-and-time.md#signing-keys)). |
| `from:` | No | Who bulk mail is from, as `email: { from: }` is written. Without it, `email:`'s address. |
| `store:` | No | The database the addresses that unsubscribed are kept in. Without it, the app's only database. |
| `link:` | No | The frontend's page the visible unsubscribe link opens: `"/unsubscribe"` unless it says. |

A mistake in any of them is
[`email.settings_invalid`](../errors/email.settings_invalid.md). Emitting
a bulk email when `email:` has no `bulk:` is
[`email.connection_required`](../errors/email.connection_required.md),
and `bulk:` needs `browser_session:` with its `origin:`
(`semantic.auth_setting_required`).

Two connections can be one provider. For a Postmark account they are two
connections to the same package, each with its own message stream, since
Postmark keeps transactional and broadcast mail on separate streams.

### The unsubscribe

Every bulk email carries a one-click unsubscribe, as Gmail and Yahoo ask of
bulk senders, written as RFC 8058 says:

```text
List-Unsubscribe: <https://notes.example/email/unsubscribe?token=…>
List-Unsubscribe-Post: List-Unsubscribe=One-Click
```

- **The mail reader's button** posts that address, and the runtime answers
  `POST /email/unsubscribe` itself, in the first API that accepts browser
  sessions. It needs no cookie and no sign-in, since the reader's provider
  posts it from its own servers. It answers `204` however often it is asked,
  and `404` with `unsubscribe_link_invalid` for a token the app didn't send.
- **The visible link**, `{{ unsubscribe_link }}`, opens your frontend's page
  at the same origin, `bulk: { link: }`, with `?token=`. Loading the page
  unsubscribes nothing, so a mail scanner that follows links changes
  nothing. The page posts the token to `POST /email/unsubscribe`, in its
  query or as `{ "token": "…" }`.
- **The token** names the address by a digest of it, never the address
  itself, with a signature made with `signing_key:`, so a link can't be made
  for someone else's address. It never expires.
- **An unsubscribe is honoured as each email is sent.** A bulk email to an
  address that unsubscribed is sent to nobody, and its delivery is done.
  One unsubscribe stops all of the app's bulk mail to that address, and
  none of its transactional mail.

A bulk email's template that doesn't write `{{ unsubscribe_link }}` is
[`email.unsubscribe_missing`](../errors/email.unsubscribe_missing.md), and
the health score checks the headers and the link in every bulk mail the dev
inbox catches ([The score's checks](#the-scores-checks)).

### Bulk mail and personal data

The addresses that unsubscribed are kept in `jadpo_unsubscribes` in
`bulk: { store: }`, each as the digest of its lower-cased text, never as the
address. The list is kept when a person is erased, so an erased person who
said no is never sent bulk mail again. The personal-data report lists the
bulk connection, as it lists the email connection, as receiving every
marked field a mail carries.

Jadpo doesn't decide who may be sent bulk mail. Whether a person consented,
or is a customer you may write to under a soft opt-in, is your app's data,
and the query that picks the readers is where you honour it. The
unsubscribe is the one rule Jadpo keeps for you.

### Through a mail package

A mail package's `provides/email.jadpo` gives the two headers as two more
parts of the message, `message.list_unsubscribe` and
`message.list_unsubscribe_post`, both `none` on transactional mail. A
package that maps both can be the bulk connection, and one that doesn't
can't, which is `email.settings_invalid`. Resend's package doesn't map
them yet.

For a provider that takes its headers as an object, as Resend's API does,
the mapping gives them to an object of the package's own:

```jadpo fragment
// in provides/email.jadpo's send: { input: { } }
headers: {
    list_unsubscribe: message.list_unsubscribe
    list_unsubscribe_post: message.list_unsubscribe_post
}
```

The object's fields take their wire names from the package's type,
`List-Unsubscribe` and `List-Unsubscribe-Post`, as every mapping's do, and
both may be `none`, which leaves them out of what is sent.

### Transactional mail sent as bulk mail

Declaring a newsletter as `EmailMessage` would send it without an
unsubscribe. The compiler can't tell what an email means, but it can see
one sent the way bulk mail is: emitted for each item of a `for` loop, or by
the action a batch's `each:` calls, with every field but `to:` and
`locale:` the same for every item. That is
[`email.sent_in_bulk`](../errors/email.sent_in_bulk.md), an error you can
decline with a reason, since a notice can rightly tell everyone the same
thing, such as a service outage. A reminder that names each person's own
book, or an invoice with their own total, is never reported.

## Built-in emails
<!-- topic: built-in-emails -->

Jadpo sends some emails itself: the magic-link email
([Magic links](08-identity.md#magic-links)) and the privacy emails
([Data requests](15-personal-data.md#data-requests)). Each works with
nothing written, and your app can change as much of it as it needs, in
five levels. Each level keeps the ones below it.

Every email, built in or your app's own, goes through your app's one
`email:` setting in `application { }`. It names a connection that
provides `email`: the built-in [SMTP driver](#the-smtp-driver) or any
package that provides it. Jadpo has no Postmark package, so `Postmark.v1` here
is a package you would write
([External services](11-integrations.md)).

```jadpo fragment
// app.jadpo
application {
    connections: {
        postmark: {
            package: Postmark.v1
            credential: config.postmark_token
        }
    }
    email: {
        connection: postmark
        from: config.mail_sender
    }
}
```

`magic_link:` with no `email:` setting is a compile error, unless it
sends its own email (level 5).

### Level 1: nothing

Jadpo renders its own email, HTML and text, in the person's language,
with Jadpo's wording ([Jadpo's own magic-link email](#jadpos-own-magic-link-email)).
Jadpo ships its wording in `en_gb` and `en_us`, and releases add
locales. If your app supports a locale Jadpo doesn't ship, you supply
the wording (level 2). Until you do, `jadpo check` fails with one error
listing every Jadpo message the locale is missing, unless the locale is
`in_progress:`, which falls back as any translation does
([Languages](10-configuration-and-time.md#languages)).

### Level 2: change the words

You write Jadpo's messages in the root `translations/<locale>.jadpo`,
under `jadpo: { }`
([Jadpo's and packages' text](10-configuration-and-time.md#jadpos-and-packages-text)):

```jadpo fragment
// translations/en_gb.jadpo
translations {
    jadpo: {
        magic_link_email: "Your link to sign in to {app_name}"
        magic_link_intro: "Someone asked to sign in to {app_name} as {address}."
        sign_in_codes_disabled: "Too many wrong codes today. Use the link in your email instead."
    }
}
```

You can reword only the messages of features your app has switched on.
Magic-link wording without `magic_link:` is an error saying the feature
is off. `jadpo translations builtin` lists the messages of the features
your app has on, with their fields. Jadpo shows no pages, so its wording
is for emails and failures only.

Every Jadpo message may also use `{app_name}`, the application's
`display_name:` ([The application's name](#the-applications-name)). An
app that needs the name translated rewords the messages.

The magic-link email uses these messages:

| Message | Fields | `en_gb` wording |
|---|---|---|
| `magic_link_email` (the subject) | | "Sign in to {app_name}" |
| `magic_link_heading` | | "Sign in" |
| `magic_link_intro` | `address: Email` | "Someone asked to sign in as {address}." |
| `magic_link_button` | | "Sign in" |
| `magic_link_code_line` | `code: SignInCode` | "Or enter this code: {code}" |
| `magic_link_expiry_line` | `expires_in: PresentationText` | "The link and the code work for {expires_in}." |
| `magic_link_ignore_line` | | "If you didn't ask to sign in, you can ignore this email." |
| `sign_in_link_expired` | | "This link has expired or has been used. Ask for a new one." |
| `sign_in_link_other_browser` | | "Open this link in the browser where you asked for it, or enter the code instead." |
| `sign_in_code_invalid` | | "That code isn't right. Check it, or ask for a new one." |
| `sign_in_codes_disabled` | | "Too many wrong codes today. Use the link in your email instead." |
| `sign_in_refused` | | "We couldn't sign you in." |
| `sign_in_return_invalid` (only with `generate_routes: false`, [Signing in from code the app writes](08-identity.md#signing-in-from-code-the-app-writes)) | | "We can't send you back there after signing in. Start again from this site." |

`expires_in` is `expires_after:` as Jadpo formats it in the email's
language: "15 minutes". The failures' wording also goes into the
per-locale failure export for client apps
([Failures for client apps](10-configuration-and-time.md#failures-for-client-apps)).

These twelve messages are in Jadpo's catalogue, with the wording above.
They are on once you declare `magic_link:`. Then they are listed,
required in your app's other locales and rewordable, the email is
written with them, and the failures' wording is in the per-locale
failure export.

The privacy address-check email uses these messages, on once `privacy:`'s
routes are:

| Message | Fields | `en_gb` wording |
|---|---|---|
| `privacy_address_check_email` (the subject) | | "Confirm your data request with {app_name}" |
| `privacy_address_check_heading` | | "Confirm your data request" |
| `privacy_address_check_intro` | `address: Email` | "Someone asked to see or erase the data held about {address}." |
| `privacy_address_check_button` | | "Confirm" |
| `privacy_address_check_expiry_line` | `expires_in: PresentationText` | "The link works for {expires_in}." |
| `privacy_address_check_ignore_line` | | "If you didn't ask, you can ignore this email." |
| `privacy_link_expired` | | "This link has expired or has been used. Ask again." |
| `privacy_person_not_found` | | "We can't find that person." |

The export-ready email:

| Message | Fields | `en_gb` wording |
|---|---|---|
| `privacy_export_email` (the subject) | | "Your data from {app_name} is ready" |
| `privacy_export_heading` | | "Your data is ready" |
| `privacy_export_intro` | | "Here is the copy of your data you asked {app_name} for." |
| `privacy_export_button` | | "Download your data" |
| `privacy_export_expiry_line` | `expires_in: PresentationText` | "The link works once, for {expires_in}." |
| `privacy_export_ignore_line` | | "If you didn't ask for this, you can ignore this email. The file is deleted when the link ends." |

The erasure-confirmed email:

| Message | Fields | `en_gb` wording |
|---|---|---|
| `privacy_erasure_confirmation_email` (the subject) | | "We'll erase your data from {app_name}" |
| `privacy_erasure_confirmation_heading` | | "We'll erase your data" |
| `privacy_erasure_confirmation_intro` | `erases_on: PresentationText` | "Everything {app_name} holds about you will be erased on {erases_on}." |
| `privacy_erasure_confirmation_button` | | "Cancel the erasure" |
| `privacy_erasure_confirmation_cancel_line` | | "If you change your mind, cancel before then and nothing is erased." |

The erasure-completed email:

| Message | Fields | `en_gb` wording |
|---|---|---|
| `privacy_erasure_completed_email` (the subject) | | "Your data has been erased from {app_name}" |
| `privacy_erasure_completed_heading` | | "Your data has been erased" |
| `privacy_erasure_completed_intro` | | "We've erased what {app_name} held about you." |
| `privacy_erasure_completed_kept_intro` | | "The law makes us keep these records for a while longer:" |
| `privacy_erasure_completed_kept_line` | `name: PresentationText`, `kept_until: PresentationText` | "{name}, until {kept_until}" |
| `privacy_erasure_completed_nothing_kept` | | "Nothing was kept." |

[Passkeys](08-identity.md#passkeys) bring no email, only the wording of
their failures, which a client app shows. These messages are on, listed,
required in your app's other locales and rewordable once you declare
`passkey:`:

| Message | `en_gb` wording |
|---|---|
| `passkey_challenge_expired` | "That took too long. Try your passkey again." |
| `passkey_rejected` | "We couldn't sign you in with that passkey. Try another passkey, or sign in with your email." |
| `passkey_already_registered` | "This passkey is already set up." |
| `passkey_limit_reached` | "You have as many passkeys as an account can hold. Remove one to add another." |
| `passkey_not_found` | "That passkey isn't on your account." |

A route with `confirm: Confirmation.passkey` brings one more, on once a
route says it:

| Message | `en_gb` wording |
|---|---|
| `confirmation_required` | "Confirm this with your passkey to go on." |

[Acting as an OAuth provider](08-identity.md#acting-as-an-oauth-provider)
brings two, on once you declare `oauth_provider:`:

| Message | `en_gb` wording |
|---|---|
| `oauth_request_expired` | "That request for access has expired. Go back to the app and start again." |
| `oauth_client_invalid` | "That app can't be registered. Give it a name and https:// addresses to return to." |

### Level 3: branding

Every email, built in or your app's own, is wrapped in your app's shared
email layout, so built-in emails carry your branding with no other
change. The layout is optional, and an app has at most one, in
`shared/emails/layout.html` and `shared/emails/layout.txt`. Without it,
Jadpo's plain layout is used. The layout is checked under the same strict
rules as [templates](#what-a-template-may-not-do), may call translations,
and receives:

| In the layout | What it is |
|---|---|
| `{{ content }}` | The rendered body: the safe-HTML type in `layout.html`, text in `layout.txt` |
| `{{ subject }}` | The email's subject line, `PresentationText` |
| `{{ locale.direction }}` | `ltr` or `rtl` ([Locales](10-configuration-and-time.md#locales)) |
| `{{ app.display_name }}` | The application's `display_name:` |

```jadpo check project=email-layout file=app.jadpo hidden
application {
    display_name: "Acme"
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

`shared/emails/layout.html`:

```jadpo check project=email-layout file=shared/emails/layout.html
<html dir="{{ locale.direction }}">
<head><title>{{ subject }}</title></head>
<body>
  <header>{{ app.display_name }}</header>
  {{ content }}
</body>
</html>
```

The layout wraps each of your app's emails: its `.html` in `layout.html`
and its `.txt` in `layout.txt`. You can keep either file without the
other. `{{ app.display_name }}` without a `display_name:` is
`email.settings_invalid`.

#### The application's name

`application { display_name: "Acme" }` in `app.jadpo`, plain text, is
required once any built-in email is switched on, such as magic links or
the privacy emails. Without it, `jadpo check` names the feature that
needs it. Templates read it as `{{ app.display_name }}`, and Jadpo's own
wording as `{app_name}`.

### Level 4: your own email

`magic_link: { email: accounts.SignInEmail }` names an `EmailMessage`
type of your app's, which Jadpo fills and sends instead of its own. The
type takes its fields from the built-in `MagicLinkEmail` with `pick:`,
and may have no others, since Jadpo fills it:

| `MagicLinkEmail` field | Type | Holds |
|---|---|---|
| `address` | `Email` | The address the link was asked for; also the email's `to:` |
| `sign_in_link` | `Url` | The link to the frontend's `link:` path, carrying the token |
| `code` | `SignInCode` | The six-digit code, text so a leading `0` stays |
| `expires_in` | `PresentationText` | How long both work, formatted by Jadpo in the email's language |

Every `EmailMessage` also has `to:` and `locale:` ([Sending](#sending)).
Jadpo sets the locale as it does for its own email
([Magic links](08-identity.md#magic-links)).

Here the app's sign-in email picks three fields. In the domain's
language file, `sign_in_email` is the email's subject line:

```jadpo fragment
// domains/accounts/emails/sign_in_email.jadpo
/// The sign-in email, in the app's own words and design.
type SignInEmail = EmailMessage {
    pick: [MagicLinkEmail.sign_in_link, MagicLinkEmail.code, MagicLinkEmail.expires_in]
}

// domains/accounts/translations/en_gb.jadpo
translations {
    sign_in_email: "Your Notes sign-in link"
    sign_in_heading: "Welcome back to Notes"
    sign_in_button: "Open Notes"
    sign_in_code_line: "Or type {code} on the sign-in page."
    sign_in_expiry: "Both work for {expires_in}."
}

// authentication.jadpo
authentication {
    ...
    sign_in: {
        magic_link: {
            email: accounts.SignInEmail
        }
    }
}
```

Its HTML template, `domains/accounts/emails/sign_in_email.html`:

```text
<!-- domains/accounts/emails/sign_in_email.html -->
<h1>{{ translations.accounts.sign_in_heading() }}</h1>
<p><a href="{{ sign_in_link }}">{{ translations.accounts.sign_in_button() }}</a></p>
<p>{{ translations.accounts.sign_in_code_line(code: code) }}</p>
<p>{{ translations.accounts.sign_in_expiry(expires_in: expires_in) }}</p>
```

The messages it calls, such as `SignInHeading` and `SignInCodeLine`, are
the domain's own `Message` types, one to a file in `translations/`. Its
`.html` and `.txt` templates sit beside it in `emails/`, and its subject
is its entry in the domain's language files. All of it follows the
strict [template rules](#what-a-template-may-not-do), and it is wrapped
in the shared layout like any of your app's emails. Your app's code never
emits `MagicLinkEmail`. [Your own magic-link email](#your-own-magic-link-email)
says how Jadpo fills and sends it.

### Level 5: your own sending

`magic_link: { send: accounts.send_sign_in_link }` names an action that
sends the email itself, through any package, instead of Jadpo sending
one. Its signature is fixed: it takes one built-in `MagicLinkRequest`
and returns `Unit`.

| `MagicLinkRequest` field | Type |
|---|---|
| `address` | `Email` |
| `sign_in_link` | `Url` |
| `code` | `SignInCode` |
| `expires_at` | `Instant` |
| `locale` | `Locale` |

Here `messages` is a connection to a package of the app's choice:

```jadpo fragment
// domains/accounts/actions/send_sign_in_link.jadpo
action send_sign_in_link(request: MagicLinkRequest) fails MessageNotSent -> Unit {
    attempt messages.send(...)
}
```

- The action runs after the request commits, like a subscriber, and is
  retried under the same rules
  ([Retries and giving up](12-jobs-and-events.md#retries-and-giving-up)).
  Its failures are a subscriber's.
- Each attempt is given a link and a code of its own, which ends the
  last attempt's. So its provider calls go under new keys each attempt,
  and keep no record of their steps: a provider that replays a key's
  first answer still sends the link that works.
- In development its provider calls are faked and logged, as every
  provider call is
  ([Provider calls in development](11-integrations.md#provider-calls-in-development)).
  The dev inbox doesn't show the mail, since Jadpo sends none.
- Levels 4 and 5 can't be combined: `email:` and `send:` on one email is
  a compile error.

### Every built-in email

The same five levels apply to each email Jadpo sends. A feature with one
email takes `email:` or `send:` directly. A feature with several takes
`emails: { }`, with one entry for each email, and each entry takes
`email:` or `send:`, never both. Delivery is always through the one
`email:` connection.

| Email | Built-in types | Sent when | Configured in |
|---|---|---|---|
| Magic link | `MagicLinkEmail`, `MagicLinkRequest` | `POST /auth/magic-link` ([Magic links](08-identity.md#magic-links)) | `authentication { sign_in: { magic_link: { email: / send: } } }` |
| Address check | `PrivacyAddressCheckEmail`, `PrivacyAddressCheckRequest` | A person asks through `POST /privacy/requests` ([Data requests](15-personal-data.md#data-requests)) | `privacy: { emails: { address_check: { } } }` |
| Export ready | `PrivacyExportEmail`, `PrivacyExportRequest` | `PrivacyExportReady` ([Export](15-personal-data.md#export)) | `privacy: { emails: { export_ready: { } } }` |
| Erasure confirmed, with its cancel link | `PrivacyErasureConfirmedEmail`, `PrivacyErasureConfirmedRequest` | `PrivacyErasureScheduled` ([Erasure](15-personal-data.md#erasure)) | `privacy: { emails: { erasure_confirmed: { } } }` |
| Erasure completed, with what was kept | `PrivacyErasureCompletedEmail`, `PrivacyErasureCompletedRequest` | `PrivacyErasureCompleted` ([Erasure](15-personal-data.md#erasure)) | `privacy: { emails: { erasure_completed: { } } }` |

```jadpo fragment
// app.jadpo
application {
    display_name: "Acme"
    privacy: {
        self_service: {}
        emails: {
            export_ready: {
                email: privacy_mail.ExportEmail
            }
            erasure_confirmed: {
                send: privacy_mail.send_erasure_confirmation
            }
        }
    }
}
```

Jadpo fills the privacy emails' fields. Every one has `address: Email`,
which is also its `to:`, and the `locale:` of the request. Each request
type, for `send:`, has the same fields, with times as `Instant` in place
of text:

| Email type | Its other fields | Request type's other fields |
|---|---|---|
| `PrivacyAddressCheckEmail` | `confirm_link: Url`, `expires_in: PresentationText` | `confirm_link: Url`, `expires_at: Instant` |
| `PrivacyExportEmail` | `download_link: Url`, `expires_in: PresentationText` (7 days) | `download_link: Url`, `expires_at: Instant` |
| `PrivacyErasureConfirmedEmail` | `erases_on: PresentationText`, `cancel_link: Url` | `erases_at: Instant`, `cancel_link: Url` |
| `PrivacyErasureCompletedEmail` | `kept: List<PrivacyKeptRecord>` | `kept: List<PrivacyKeptRecord>` |

`PrivacyKeptRecord` has two fields:

- `name: PresentationText`, the kept record's wording. It is the
  entity's entry in its domain's language files, which every entity
  marked `Erasure.retained` must have.
- `kept_until: PresentationText`, the end of its retention, in the
  email's language.

A template walks `kept` with `for`. The address-check link lasts 15
minutes, as a magic link does.

## Documents
<!-- topic: documents -->

A document is something your app renders for people to keep, such as an
invoice. The `documents` capability renders a typed template to HTML or
PDF, exactly as email renders a message. A document is a
`type X = Document { ... }` whose fields are the values its template
uses. It lives in its domain's `documents/` folder, beside its `.html`
template. The template follows the strict
[template rules](#what-a-template-may-not-do), reads `translations.` in
the locale it is given, and is wrapped in the optional
`shared/documents/layout.html`.

Here an invoice is rendered to HTML, and a test reads what it gives.

The document's type, `domains/billing/documents/invoice_document.jadpo`:

```jadpo check project=documents-invoice file=domains/billing/documents/invoice_document.jadpo
/// An invoice as the customer receives it.
type InvoiceDocument = Document {
    number: Text
    customer_name: Text
    total: PresentationText
}
```

Its template, `domains/billing/documents/invoice_document.html`:

```jadpo check project=documents-invoice file=domains/billing/documents/invoice_document.html
<h1>{{ translations.billing.invoice_heading(number: number) }}</h1>
<p>{{ customer_name }}</p>
<p>{{ total }}</p>
```

Its heading is one of the domain's messages,
`domains/billing/translations/invoice_heading.jadpo`:

```jadpo check project=documents-invoice file=domains/billing/translations/invoice_heading.jadpo
/// An invoice's heading.
type InvoiceHeading = Message {
    number: Text
}
```

`domains/billing/translations/en_gb.jadpo`:

```jadpo check project=documents-invoice file=domains/billing/translations/en_gb.jadpo
translations {
    invoice_heading: "Invoice {number}"
}
```

The layout every document is wrapped in, `shared/documents/layout.html`:

```jadpo check project=documents-invoice file=shared/documents/layout.html
<!doctype html>
<html dir="{{ locale.direction }}">
<body>
{{ content }}
</body>
</html>
```

`app.jadpo` gives the app's name and its one locale:

```jadpo check project=documents-invoice file=app.jadpo
application {
    display_name: "Acme"
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

A test beside the type renders one,
`domains/billing/documents/invoice_document.test.jadpo`:

```jadpo check project=documents-invoice file=domains/billing/documents/invoice_document.test.jadpo
test "an invoice is rendered to HTML, its values escaped" {
    var html: Text = documents.html(
        InvoiceDocument {
            number: "INV-7"
            customer_name: "Ada <Lovelace> & Co"
            total: "£12.50"
        },
        locale: Locale.en_gb
    )
    assert html == "<!doctype html>\n<html dir=\"ltr\">\n<body>\n<h1>Invoice INV-7</h1>\n<p>Ada &lt;Lovelace&gt; &amp; Co</p>\n<p>£12.50</p>\n\n</body>\n</html>\n"
}
```

- `documents.html(document, locale:)` gives the rendered HTML as `Text`,
  for previews and for a PDF to be made from. It is pure, so a test reads
  what it gives, and it may be called wherever a translation may.
- The template reads the document's fields and `locale`, the locale it
  is rendered in: `{{ locale.direction }}`, and translations and
  `text.format` written in it without a `locale:`. It may include an
  email partial as an email's template does
  ([Partials](#partials-pieces-several-emails-share)).
- What it writes out is escaped as an email's HTML is
  ([What is written out](#what-is-written-out)): `&`, `<`, `>`, `"` and
  `'` become character references, a translation's placeholders
  included. Markup goes in only as an `Html` value, which holds only what
  the sanitiser keeps ([Text formats](19-standard-library.md#text-formats)).
- The layout reads `content`, the document's HTML, written as it is, and
  `locale`. `documents: { layout: "shared/documents/letterhead.html" }`
  names another file in `shared/documents/` as the layout. Leave it out
  and `shared/documents/layout.html` is used if it exists, and Jadpo's
  plain layout otherwise: the template's own HTML, as it is.
- A document with no template, a template beside no document and a file
  in `shared/documents/` that isn't the layout are
  `email.template_missing`; a field the template never writes is
  `email.field_unused`, which you can decline; a template that does more
  than read, translate and format is `email.template_not_allowed`; and a
  `documents:` that holds anything else, or names a layout that isn't
  there, is `documents.settings_invalid`.

### PDFs

`documents.pdf(document, locale:)` renders the same HTML and gives the
PDF the connection `documents: { connection: }` names makes of it, as
`Bytes`. That connection is a package that provides `documents`
([How a package provides a capability](11-integrations.md#how-a-package-provides-a-capability)),
here a hosted API's, Acme PDF. Rendering is heavy work, so a subscriber
does it: issuing an invoice emits an event, and its subscriber renders
the invoice and keeps the PDF with `put`.

`app.jadpo` names the connection that makes PDFs:

```jadpo check project=documents-pdf file=app.jadpo
application {
    display_name: "Acme"
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
        invoices: {
            driver: Driver.disk
            path: "/var/lib/acme/invoices"
        }
        pdfs: {
            package: AcmePdf.v1
            credential: config.pdf_key
            host: config.pdf_host
            paper: "a4"
        }
    }
    documents: {
        connection: pdfs
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=documents-pdf file=config.jadpo hidden
config {
    database_url: PostgresUrl
    pdf_host: Url {
        default: "https://pdf.invalid"
    }
    pdf_key: Text {
        secret: true
    }
}
```

```jadpo check project=documents-pdf file=shared/providers/acme_pdf/v1/package.jadpo hidden
/// Acme PDF: a hosted API that turns HTML into a PDF, as the `documents`
/// capability.
package AcmePdf.v1 {
    licence: Licence.apache_2_0
    jadpo: "1.0"
}
```

```jadpo check project=documents-pdf file=shared/providers/acme_pdf/v1/provider.jadpo hidden
/// Acme PDF's API, each request carrying the account's API key as a
/// bearer credential. The connection gives its address in `host:` and the
/// paper each PDF is printed on in `paper:`.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    error_code: "error"
    max_concurrent: 2
    settings: {
        paper: Text
    }
}
```

```jadpo check project=documents-pdf file=shared/providers/acme_pdf/v1/resources/pdfs.jadpo hidden
public resource pdfs {
    render: {
        method: HttpMethod.post
        path: "/v1/pdfs"
        input: RenderRequest
        output: RenderedPdf
        changes: false
        failures: []
        source: PackageSource.written
    }
}
```

```jadpo check project=documents-pdf file=shared/providers/acme_pdf/v1/types/render_request.jadpo hidden
/// HTML to print, and the paper to print it on.
public type RenderRequest = Object {
    html: Text {
        personal: PersonalData.identifying
    }
    paper: Text {
        personal: none
    }
}
```

```jadpo check project=documents-pdf file=shared/providers/acme_pdf/v1/types/rendered_pdf.jadpo hidden
/// The PDF printed, its bytes in Base64.
public type RenderedPdf = Object {
    pdf: Bytes
}
```

```jadpo check project=documents-pdf file=shared/providers/acme_pdf/v1/provides/documents.jadpo hidden
/// Prints each document's HTML as one PDF on the connection's paper, the
/// PDF's bytes read from the answer.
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

```jadpo check project=documents-pdf file=domains/billing/documents/invoice_document.jadpo hidden
use billing/types { InvoiceText }

/// An invoice as the customer receives it.
type InvoiceDocument = Document {
    number: InvoiceText
    customer_name: InvoiceText
    total: InvoiceText
}
```

```jadpo check project=documents-pdf file=domains/billing/documents/invoice_document.html hidden
<h1>Invoice {{ number }}</h1>
<p>{{ customer_name }}</p>
<p>{{ total }}</p>
```

```jadpo check project=documents-pdf file=domains/billing/types/invoice_text.jadpo hidden
/// A line of an invoice.
type InvoiceText = Text {
    min_length: 1
    max_length: 200
}
```

The invoice keeps its PDF in a `File` field,
`domains/billing/entities/invoice.jadpo`:

```jadpo check project=documents-pdf file=domains/billing/entities/invoice.jadpo
use billing/types { InvoiceText }

/// An invoice issued to a customer, and its PDF once rendered.
entity Invoice {
    id: Uuid
    number: InvoiceText
    customer_name: InvoiceText
    total: InvoiceText
    pdf: File? {
        store: invoices
        max_size: 5mb
        types: [FileType.pdf]
    }

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
        update: [Access.system]
    }
}
```

```jadpo check project=documents-pdf file=domains/billing/events/invoice_issued.jadpo hidden
use billing/entities { Invoice }

/// An invoice was issued.
type InvoiceIssued = Event {
    invoice_id: Invoice.id
}
```

```jadpo check project=documents-pdf file=domains/billing/failures/invoice_not_rendered.jadpo hidden
/// The PDF service didn't render an invoice in time.
type InvoiceNotRendered = Failure {
    kind: FailureKind.unavailable
    message: "The invoice couldn't be rendered yet."
}
```

```jadpo check project=documents-pdf file=domains/billing/failures/invoice_not_kept.jadpo hidden
/// The invoices store had no room for an invoice's PDF.
type InvoiceNotKept = Failure {
    kind: FailureKind.unavailable
    message: "There was no room to keep the invoice."
}
```

```jadpo check project=documents-pdf file=domains/billing/actions/issue_invoice.jadpo hidden
use billing/entities { Invoice }
use billing/types { InvoiceText }
use billing/events { InvoiceIssued }

/// Issues an invoice; its PDF follows in a subscriber.
action issue_invoice(
    number: InvoiceText,
    customer_name: InvoiceText,
    total: InvoiceText
) -> Invoice {
    var invoice: Invoice = Invoice.create {
        set: {
            number: number
            customer_name: customer_name
            total: total
            pdf: none
        }
    }
    emit InvoiceIssued {
        invoice_id: invoice.id
    }
    return invoice
}
```

The action the subscriber runs renders the invoice and keeps its PDF,
`domains/billing/actions/render_invoice.jadpo`:

```jadpo check project=documents-pdf file=domains/billing/actions/render_invoice.jadpo
use app { invoices }
use billing/entities { Invoice, InvoiceNotFound }
use billing/failures { InvoiceNotKept, InvoiceNotRendered }
use billing/documents { InvoiceDocument }

/// Renders an invoice to a PDF and keeps it on the invoice.
action render_invoice(
    invoice_id: Invoice.id
) fails InvoiceNotFound, InvoiceNotRendered, InvoiceNotKept -> Unit {
    var invoice: Invoice = attempt Invoice.get(invoice_id)
    var pdf: Bytes = attempt documents.pdf(
        InvoiceDocument {
            number: invoice.number
            customer_name: invoice.customer_name
            total: invoice.total
        },
        locale: Locale.en_gb
    ) {
        timed_out: InvoiceNotRendered
    }
    var file: File = attempt invoices.put(pdf, FileType.pdf) {
        storage_full: InvoiceNotKept
    }
    Invoice.update(invoice) {
        set: {
            pdf: file
        }
    }
}
```

`domains/billing/subscribers/render_issued.jadpo`:

```jadpo check project=documents-pdf file=domains/billing/subscribers/render_issued.jadpo migrate=initial
use billing/actions { render_invoice }
use billing/events { InvoiceIssued }

/// Renders each invoice issued.
subscriber render_issued {
    on: InvoiceIssued
    run: render_invoice(event.invoice_id)
}
```

A test issues an invoice and finds its PDF kept on the next line,
`domains/billing/actions/issue_invoice.test.jadpo`:

```jadpo check project=documents-pdf file=domains/billing/actions/issue_invoice.test.jadpo
use billing/entities { Invoice }

test "an issued invoice is rendered to a PDF and kept" {
    var invoice: Invoice = issue_invoice("INV-7", "Ada", "£12.50")
    assert invoice.pdf == none
    var kept: Invoice = attempt Invoice.get(invoice.id)
    assert kept.pdf != none
}
```

- `documents.pdf(document, locale:)` gives the PDF's `Bytes`, made from
  the HTML `documents.html` gives. It is an outside call, so it is made
  outside a transaction, as `put` is
  ([Outside calls hold no transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).
- The connection turns HTML into a PDF: a package that provides
  `documents`, mapping the capability onto one of its operations that
  changes nothing at the provider. The connection `documents:` names
  needs no `domains:`, since only `documents.pdf` calls it. A
  `documents.pdf` with no `documents: { connection: }`, and a
  `connection:` naming one that doesn't provide `documents`, are
  `documents.settings_invalid`.
- A render that takes longer than the connection's `timeout:` on every
  attempt ends in `timed_out`, which its `attempt` maps to one of your
  `unavailable` failures, so the subscriber's delivery tries again. A
  provider that can't be reached is the runtime's `unavailable`, tried
  again the same way.
- Rendering is heavy work, so it runs in subscribers, never in a route,
  and no more renders run at once than the provider's `max_concurrent:`
  allows ([How polls and `max_concurrent:` run](11-integrations.md#how-polls-and-max_concurrent-run)).
  A `documents.pdf` call a route's action reaches, itself or through
  what it calls, is
  [`documents.pdf_in_route`](../errors/documents.pdf_in_route.md), which
  names the subscriber shape.
- In tests and `jadpo dev` the capability's fake answers every render
  with a placeholder PDF, the same bytes each time, and the provider is
  asked nothing, except that `jadpo dev` renders through a service it
  runs, such as Gotenberg, unless `--fake` names its connection. A test renders through an action, never calling
  `documents.pdf` itself, and reads the HTML with `documents.html`
  ([Provider calls and capabilities in tests](13-testing.md#provider-calls-and-capabilities-in-tests)).
- `jadpo package conform <package> documents` proves a package renders
  ([Proving a package works](11-integrations.md#proving-a-package-works)).

A provider may answer with the PDF itself rather than JSON holding its
bytes, as Gotenberg does: its operation's `output:` is `Bytes`, read
whole, and its mapping reads `pdf: response`
([An answer read whole](11-integrations.md#an-answer-read-whole)).
Gotenberg's package runs it as a service that `jadpo dev` starts beside
the app, so the same invoice renders with nothing hosted elsewhere
([Running a service in a container](11-integrations.md#running-a-service-in-a-container)):
the connection is `pdfs: { package: Gotenberg.v9  paper: "A4" }` in
place of Acme PDF's, and nothing else in the app changes.

## Search
<!-- topic: search -->

[Add search to a list](../guides/15-add-search-to-a-list.md) does the whole job, start to finish.

Give an entity a `search:` section and people can search its records by
words. The compiler generates the index, keeps it up to date and
generates its migration, and a query finds records with `matches`. The
search runs on PostgreSQL's full-text search, so you need nothing else:
`app.jadpo` names no connection for it.

`search:`, `matches`, `SearchLanguage` and `SearchText` are built into Jadpo.
`Todo`, `TodoView` and `find_todos` are your app's, shown here.

`domains/planning/entities/todo.jadpo`:

```jadpo check project=search file=domains/planning/entities/todo.jadpo
/// Something to do.
entity Todo {
    id: Uuid
    title: Text {
        max_length: 200
    }
    notes: Text? {
        max_length: 2000
    }

    search: {
        fields: [title, notes]
        language: SearchLanguage.english
    }
}
```

`domains/planning/types/todo_view.jadpo`, what a list shows of each:

```jadpo check project=search file=domains/planning/types/todo_view.jadpo
use planning/entities { Todo }

/// A todo in a list.
type TodoView = Output {
    pick: [Todo.id, Todo.title]
}
```

`domains/planning/queries/find_todos.jadpo`:

```jadpo check project=search file=domains/planning/queries/find_todos.jadpo
use planning/entities { Todo }
use planning/types { TodoView }

/// The todos whose words match a search, best first.
query find_todos(phrase: SearchText) -> List<TodoView> {
    from: Todo
    where: Todo matches phrase
    limit: 20
}
```

```jadpo check project=search file=app.jadpo hidden
application {}
```

This test adds two todos with an action of the app, and finds one. "packing"
finds "Pack" because the search reduces each word to its stem.

`domains/planning/actions/add_todo.jadpo`:

```jadpo check project=search file=domains/planning/actions/add_todo.jadpo
use planning/entities { Todo }

/// Adds a todo.
action add_todo(title: Todo.title, notes: Todo.notes) -> Todo {
    return Todo.create {
        set: {
            title: title
            notes: notes
        }
    }
}
```

`domains/planning/queries/find_todos.test.jadpo`:

```jadpo check project=search file=domains/planning/queries/find_todos.test.jadpo
use planning/entities { Todo }
use planning/types { TodoView }
use planning/actions { add_todo }

test "a word finds the todos that hold it" {
    var van_todo: Todo = add_todo("Pack the van", none)
    var watering: Todo = add_todo("Water plants", none)
    assert van_todo.title == "Pack the van"
    assert watering.title == "Water plants"
    var packing_todos: List<TodoView> = find_todos("packing")
    assert list.map(packing_todos, item -> item.title) == ["Pack the van"]
}
```

- **The fields.** `fields:` lists text fields of the entity (a type built
  on `Text`, kept in one text column), by name. Fields listed first count
  most when ordering results: the first field's words weigh most, then
  the second's and the third's, and the fourth and every field after it
  weigh least, PostgreSQL's four weights. A field that is `none` has no
  words.
- **The language.** `language:` is one of `SearchLanguage`'s, PostgreSQL
  16's text search languages: `arabic`, `armenian`, `basque`, `catalan`,
  `danish`, `dutch`, `english`, `finnish`, `french`, `german`, `greek`,
  `hindi`, `hungarian`, `indonesian`, `irish`, `italian`, `lithuanian`,
  `nepali`, `norwegian`, `portuguese`, `romanian`, `russian`, `serbian`,
  `simple`, `spanish`, `swedish`, `tamil`, `turkish` and `yiddish`. It
  reduces each word to its stem, so "packing" finds "pack", and leaves out
  its stop words, such as "the". `simple` stems nothing and leaves nothing
  out. A PostgreSQL search always says its language: there is no default.
- **The phrase.** `matches` takes a `SearchText`
  ([Values and types](02-values-and-types.md)), what people type into
  search boxes: 1 to 200 characters with no line breaks, tabs or other
  control characters. It is read as words, quoted phrases and `-word`,
  never raw query syntax: `pack "the van" -books` finds records with
  "pack" and the phrase "the van" but not "books". Every word must match;
  an `or` someone types is a word like any other, and a stop word in most
  languages. A phrase of only stop words, or of no words, finds nothing.
- **The order.** With no `order:`, the best matches come first, then by
  `id`, in keyset pages like every other list
  ([Pages](06-reads-and-writes.md#pages)): a page's cursor holds the last
  record's rank and `id`. A record's rank is worked out from its own
  words and the phrase alone. With an `order:`, the records that match
  come in that order instead.
- **Where `matches` stands.** On a `where:` line of a list or a page,
  alone or joined to other conditions by `and`, once in a query. Not
  under `not` or `or`, not in `where_present:`, an include or an
  aggregate query, and not beside a `nearest` or `geo.distance` order
  (`query.condition_unsupported`).
- `search:` replaces the full-text index `kind:`
  ([Special kinds of index](05-data.md#special-kinds-of-index)): one
  declaration, not an index plus hand-written conditions.

### A page at a time

A long list comes a page at a time: the query returns a `Page<TodoView>` and
says where each page starts. `TodoSearch` is your app's, and `PageSize` and
`PageCursor` are built in.

`domains/planning/types/todo_search.jadpo`:

```jadpo check project=search file=domains/planning/types/todo_search.jadpo
/// What someone typed into the search box, and where its page starts.
type TodoSearch = Input {
    phrase: SearchText
    page_size: PageSize {
        default: 2
    }
    after: PageCursor {
        optional: true
    }
}
```

`domains/planning/queries/search_todos.jadpo`:

```jadpo check project=search file=domains/planning/queries/search_todos.jadpo migrate=initial
use planning/entities { Todo }
use planning/types { TodoSearch, TodoView }

/// The todos whose words match a search, best first, a page at a time.
query search_todos(asked: TodoSearch) -> Page<TodoView> {
    from: Todo
    where: Todo matches asked.phrase
    page: {
        size: asked.page_size
        after: asked.after
    }
}
```

The test adds four todos and searches them a page of two at a time.
"Pack books" matches in its title and its notes, so it comes first.

`domains/planning/queries/search_todos.test.jadpo`:

```jadpo check project=search file=domains/planning/queries/search_todos.test.jadpo
use planning/entities { Todo }
use planning/types { TodoSearch, TodoView }
use planning/actions { add_todo }

/// Titles joined by commas.
type TitleList = Text {}

/// The titles a page holds, in order.
function titles(page: Page<TodoView>) -> TitleList {
    return TitleList(text.join(list.map(page.items, item -> item.title), ", "))
}

test "the best matches come first, a page at a time" {
    var in_notes: Todo = add_todo("Call the bank", "ask about packing boxes")
    var in_title: Todo = add_todo("Pack the van", none)
    var in_both: Todo = add_todo("Pack books", "packing tape too")
    var watering: Todo = add_todo("Water plants", none)
    var first: Page<TodoView> = search_todos(
        TodoSearch {
            phrase: "packing"
        }
    )
    assert titles(first) == "Pack books, Pack the van"
    var second: Page<TodoView> = search_todos(
        TodoSearch {
            phrase: "packing"
            after: first.next
        }
    )
    assert titles(second) == "Call the bank"
    assert second.next == none
    assert in_notes.title == "Call the bank"
    assert in_title.title == "Pack the van"
    assert in_both.title == "Pack books"
    assert watering.title == "Water plants"
}

test "a quoted phrase, a word left out, and or as a word" {
    var van_todo: Todo = add_todo("Pack the van", none)
    var books: Todo = add_todo("Pack books", "the van is full")
    assert van_todo.title == "Pack the van"
    assert books.title == "Pack books"
    var phrase: Page<TodoView> = search_todos(
        TodoSearch {
            phrase: "\"pack the van\""
            page_size: 10
        }
    )
    assert titles(phrase) == "Pack the van"
    var no_books: Page<TodoView> = search_todos(
        TodoSearch {
            phrase: "pack -books"
            page_size: 10
        }
    )
    assert titles(no_books) == "Pack the van"
    var both_words: Page<TodoView> = search_todos(
        TodoSearch {
            phrase: "books or van"
            page_size: 10
        }
    )
    assert titles(both_words) == "Pack books"
    var stop_words: Page<TodoView> = search_todos(
        TodoSearch {
            phrase: "the"
            page_size: 10
        }
    )
    assert stop_words.items == []
}
```

### How it is kept

The words are a column of the entity's table that PostgreSQL works out
from the fields on every write, `jadpo_search`, so they can never
disagree with the record, and a GIN index finds the records that match.
`jadpo migrate new` writes both; the migration for the todos above holds:

```sql
CREATE TABLE "todo" (
    "id" uuid NOT NULL,
    "title" text NOT NULL,
    "notes" text,
    "jadpo_search" tsvector GENERATED ALWAYS AS (setweight(to_tsvector('english'::regconfig, coalesce("title", '')), 'A') || setweight(to_tsvector('english'::regconfig, coalesce("notes", '')), 'B')) STORED,
    CONSTRAINT "todo_pkey" PRIMARY KEY ("id")
);
CREATE INDEX "todo_jadpo_search_idx" ON "todo" USING gin ("jadpo_search");
```

- **No decision to make.** Adding `search:` to an entity that already
  has records adds the column, which PostgreSQL fills for every record
  there, and its index. Changing `fields:` or `language:` makes the
  column again from them, its index with it; removing `search:` drops
  both. None needs a backfill or an acceptance, since the column holds
  nothing that isn't in the fields.
- **The column's name is Jadpo's.** An entity with `search:` can't have a
  field stored as `jadpo_search`.
- **Lifecycle.** Like every index the compiler derives, the index holds
  only the records the entity's `visible:` lets queries see
  ([Indexes](05-data.md#indexes)).

`jadpo sql search_todos` shows the statement, the rank selected beside
the record's fields and each page starting after the last one's rank and
`id`:

```sql
SELECT "id", "title", ts_rank("jadpo_search", websearch_to_tsquery('english'::regconfig, $1))::float8 AS "jadpo_rank"
FROM "todo"
WHERE "jadpo_search" @@ websearch_to_tsquery('english'::regconfig, $1)
  AND ($2 IS NULL OR ts_rank("jadpo_search", websearch_to_tsquery('english'::regconfig, $1))::float8 < $2 OR (ts_rank("jadpo_search", websearch_to_tsquery('english'::regconfig, $1))::float8 = $2 AND "id" > $3))
ORDER BY "jadpo_rank" DESC, "id" ASC
LIMIT $4
```

### Search and policy

A search is a query, so policy filters its records exactly as it filters
any query's, in the same statement and before the page is cut
([When policy says no](09-policy.md#when-policy-says-no)). A search never
shows a record or a field its caller can't read:

- **Records.** Only the records the caller may read are searched. A
  record's rank comes from its own words and the phrase, never from
  other records, so a record the caller can't see never moves one they
  can, never changes where a page ends and is never counted: a `Page`
  holds no total.
- **Fields.** Which records match a search, and how well, shows the
  words of every field it lists. So each field in `fields:` must be one
  everyone who may run the query may read, as a condition's must
  ([What else shows a field](09-policy.md#what-else-shows-a-field));
  otherwise `policy.output_field_unproved` names the `matches` line.
- **No snippets.** A result is the query's output type: no highlighted
  text from a field the output doesn't pick.

Here each member reads only their own notes. Bob's note uses the word
three times, but Ann's search never finds it, and her two notes come one
to a page as if Bob's weren't there:

```jadpo check project=search-policy file=app.jadpo hidden
use notes/entities { Member }

application {}

principal {
    user: {
        subject: Member.handle
    }
}
```

```jadpo check project=search-policy file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "notes_session"
    }
}
```

```jadpo check project=search-policy file=domains/notes/types/handle.jadpo hidden
/// What a member signs in as.
type Handle = Text {
    min_length: 3
    max_length: 40
}
```

```jadpo check project=search-policy file=domains/notes/types/note_text.jadpo hidden
/// What a note says.
type NoteText = Text {
    max_length: 2000
}
```

```jadpo check project=search-policy file=domains/notes/failures/handle_taken.jadpo hidden
/// Another member signed up with the handle first.
type HandleTaken = Failure {
    kind: FailureKind.conflict
    message: "That handle is taken."
}
```

```jadpo check project=search-policy file=domains/notes/entities/member.jadpo hidden
use notes/types { Handle }

/// Someone who signs in.
entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
    }
}
```

`domains/notes/entities/note.jadpo`:

```jadpo check project=search-policy file=domains/notes/entities/note.jadpo
use notes/entities { Member }
use notes/types { NoteText }

/// A member's note, which only they may read.
entity Note {
    id: Uuid
    owner_id: Member.id {
        on_delete: OnDelete.cascade
    }
    body: NoteText

    policy: {
        create: [owner_id]
        read: [owner_id]
    }

    search: {
        fields: [body]
        language: SearchLanguage.english
    }
}
```

```jadpo check project=search-policy file=domains/notes/types/note_view.jadpo hidden
use notes/entities { Note }

/// A note in a list.
type NoteView = Output {
    pick: [Note.id, Note.body]
}
```

`domains/notes/queries/search_notes.jadpo`:

```jadpo check project=search-policy file=domains/notes/queries/search_notes.jadpo migrate=initial
use notes/entities { Note }
use notes/types { NoteView }

/// The caller's notes that match a search, best first, one at a time.
query search_notes(user: Principal.user, phrase: SearchText, after: PageCursor?) -> Page<NoteView> {
    from: Note
    where: Note matches phrase
    page: {
        size: 1
        after: after
    }
}
```

```jadpo check project=search-policy file=domains/notes/actions/register.jadpo hidden
use notes/entities { Member }
use notes/types { Handle }
use notes/failures { HandleTaken }

/// Registers a member; anyone may.
action register(handle: Handle) fails HandleTaken -> Member {
    return attempt Member.create {
        set: {
            handle: handle
        }
        conflict: {
            Member.handle: HandleTaken
        }
    }
}
```

```jadpo check project=search-policy file=domains/notes/actions/write_note.jadpo hidden
use notes/entities { Note }
use notes/types { NoteText }

/// Writes a note for its owner.
action write_note(owner: Principal.user, body: NoteText) -> Note {
    return Note.create {
        set: {
            owner_id: owner.id
            body: body
        }
    }
}
```

`domains/notes/queries/search_notes.test.jadpo`:

```jadpo check project=search-policy file=domains/notes/queries/search_notes.test.jadpo
use notes/entities { Member, Note }
use notes/types { NoteView }
use notes/actions { register, write_note }

test "a search finds only the caller's notes, and others' never move them" {
    var ann: Member = attempt register("ann")
    var bob: Member = attempt register("bob")
    var budget_plan: Note = write_note(Principal.user(ann), "budget plan")
    var budget_review: Note = write_note(
        Principal.user(ann),
        "budget review, and the budget after it"
    )
    var bobs_note: Note = write_note(Principal.user(bob), "budget budget budget")
    assert budget_plan.body == "budget plan"
    assert budget_review.body == "budget review, and the budget after it"
    assert bobs_note.body == "budget budget budget"
    var first: Page<NoteView> = search_notes(Principal.user(ann), "budget", none)
    assert list.map(first.items, item -> item.body) == ["budget review, and the budget after it"]
    var second: Page<NoteView> = search_notes(Principal.user(ann), "budget", first.next)
    assert list.map(second.items, item -> item.body) == ["budget plan"]
    assert second.next == none
    var bobs: Page<NoteView> = search_notes(Principal.user(bob), "budget", none)
    assert list.map(bobs.items, item -> item.body) == ["budget budget budget"]
    assert bobs.next == none
}
```

### Search and personal data

A field marked `personal:` may be searched
([Marking personal fields](15-personal-data.md#marking-personal-fields)).
Its words are kept only in its record's own row, worked out from the
field, so whatever clears or deletes the field (erasure, anonymising,
retention) clears its words in the same statement, and nothing is copied
anywhere else. A field of a sensitive category, such as
`PersonalData.health`, is searched like any other, and each record a
search of one finds leaves an entry in the
[access records](15-personal-data.md#access-records).
An [encrypted field](15-personal-data.md#encrypted-fields) is never
searched.

### An engine instead of PostgreSQL

Search is the `search` capability, so an engine's package, such as
Meilisearch, Typesense, Algolia or OpenSearch, can fill it.
`search: { fields: [...]  language: ...  store: products_index }` names a
connection whose package provides `search`. The engine's package does the
whole job: it upserts a record's searchable fields, removes a record, and
queries by words with equality filters
([How a package provides a capability](11-integrations.md#how-a-package-provides-a-capability)).

```jadpo fragment
// domains/catalogue/entities/product.jadpo
entity Product {
    ...
    search: {
        fields: [name, description]
        language: SearchLanguage.english
        store: products_index
    }
}
```

- **What the engine holds.** Each record is one document, kept under its
  `id`, which must be a `Uuid`: each field `fields:` lists, by its name,
  and, for a record that belongs to a tenant, its tenancy reference
  ([Tenancy](09-policy.md#tenancy)). One connection is one index, so it
  keeps one entity's records. `language:` is still written: development
  and tests search on PostgreSQL, below. Anything wrong with `store:` is
  `search.settings_invalid`.
- **Only equality filters reach an engine.** A `matches` query on an
  entity whose search uses an engine may only have `where:` and
  `where_present:` lines that test `==` on what a document holds, against
  a parameter or text, and gives its records best first, with no
  `order:`. Anything else is `query.condition_unsupported` naming
  PostgreSQL search, which can filter any way. A filter whose
  `where_present:` value is `none` is left out.
- **Ids from the engine, records through policy.** The engine returns
  ranked ids, filtered by the query's equality filters, a tenant's among
  them. Jadpo then reads those records through the query, by `id`, with
  policy, the lifecycle's `visible:` and every line applied as for any
  query ([Policy](09-policy.md)), so a result is never one the caller
  couldn't read, and keeps the engine's order. When policy hides some,
  the engine is asked for more until the page is full or the engine has
  no more, up to its 1,000 best. A page's cursor says how many of the
  engine's best it has passed, so a record the caller can't see never
  moves one they can. An engine that can't be reached, or refuses, makes
  the search `unavailable`.
- **Kept up to date after commit.** Every committed change to a
  document's fields, the record's create and delete included, a cascade's
  and a purge's too, reaches the engine through the outbox as the
  mapping's upsert or remove, and is retried like any delivery
  ([Delivery: at least once, safe to repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)).
  The delivery reads the record as it is then, so a repeat sends the same
  again. Erasing a person removes their records from the index
  ([Erasure](15-personal-data.md#erasure)), as their deletion does. Once
  the engine has answered, the record is read again, and one that changed
  or went while its document was out is sent again or taken out, so the
  engine never keeps a document its record no longer has.
- **Rebuilding the index.** `jadpo search reindex <Entity>` sends every
  record's document again, as the outbox does, from the entity's records
  ([`jadpo search reindex`](14-tooling.md#jadpo-search-reindex)), so an
  index that was emptied, is new, or fell out of step answers every
  search as the records say. A record erased before is gone, so it is
  never sent, and nothing but the document's fields is.
- **Engine features** (synonyms, ranking rules, typo tolerance settings,
  which fields can be filtered) are the package's own operations, called
  from a domain the connection lists.
- **Development and tests use PostgreSQL search** whatever production
  uses, so nothing leaves the machine and no engine is needed to run a
  test: the `search` capability's fake answers each search with
  PostgreSQL's ranked ids of the same records, filtered the same way, and
  they are read back through the query as an engine's are. The words'
  column and its index are kept for it, in every database, from the same
  migrations.

## Bot protection
<!-- topic: bot-protection -->

Bot protection stops scripts from using a public form, such as a sign-up
or a demo request. The browser shows a challenge widget, and your app
checks the token it gives. `bot_check` is a capability with one
operation, checking a token: pass or fail. A package fills it, such as
Cloudflare Turnstile, hCaptcha or reCAPTCHA, and you name its connection
in `application { }`. A route asks for the check with `bot_check: true`.

Here a sales desk checks its demo requests through Acme Shield, a provider
the app describes in its own integration; an installed package is
connected the same way. `app.jadpo` names the connection:

```jadpo check project=bot-protection file=app.jadpo
application {
    connections: {
        shield: {
            package: AcmeShield.v1
            credential: config.shield_key
            host: config.shield_host
            site_key: config.shield_site
        }
    }
    bot_check: {
        connection: shield
    }
}
```

`config.jadpo`:

```jadpo check project=bot-protection file=config.jadpo
config {
    shield_host: Url {
        default: "https://shield.example"
    }
    shield_key: Text {
        secret: true
    }
    shield_site: Text
}
```

`policy.jadpo` lets anyone ask for a demo:

```jadpo check project=bot-protection file=policy.jadpo
use sales

policy {
    actions: {
        sales.request_demo: [Access.public]
    }
}
```

`domains/sales/types/demo_form.jadpo`:

```jadpo check project=bot-protection file=domains/sales/types/demo_form.jadpo
/// A demo request.
type DemoForm = Input {
    company: Text {
        max_length: 80
    }
}
```

`domains/sales/types/demo_received.jadpo`:

```jadpo check project=bot-protection file=domains/sales/types/demo_received.jadpo
/// A demo request taken.
type DemoReceived = Output {
    company: Text {
        max_length: 80
    }
}
```

`domains/sales/actions/request_demo.jadpo`:

```jadpo check project=bot-protection file=domains/sales/actions/request_demo.jadpo
use sales/types { DemoForm, DemoReceived }

/// Takes a demo request.
action request_demo(enquiry: DemoForm) -> DemoReceived {
    return DemoReceived {
        company: enquiry.company
    }
}
```

The route asks for the check, in `domains/sales/routes/demo_requests.jadpo`:

```jadpo check project=bot-protection file=domains/sales/routes/demo_requests.jadpo
use sales/types { DemoForm, DemoReceived }
use sales/actions { request_demo }

/// Demo requests, which scripts can't send.
routes DemoRequests {
    prefix: /demo-requests

    POST / {
        authentication: RouteAuthentication.none
        input: DemoForm
        output: DemoReceived
        status: SuccessStatus.created
        run: request_demo(input)
        bot_check: true
    }
}
```

The integration, in `shared/providers/acme_shield/v1/`, describes the provider's one operation and
maps the check onto it ([How a package checks a token](#how-a-package-checks-a-token)).
`package.jadpo` and `provider.jadpo`:

```jadpo check project=bot-protection file=shared/providers/acme_shield/v1/package.jadpo
/// Acme Shield.
package AcmeShield.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=bot-protection file=shared/providers/acme_shield/v1/provider.jadpo
/// Acme Shield's token check, each request carrying the account's key as
/// a bearer credential.
provider {
    protocol: Protocol.json_http
    credential: CredentialScheme.bearer
    error_code: "code"
    settings: {
        site_key: Text
        score_threshold: Decimal {
            default: 0.5
        }
    }
}
```

`resources/siteverify.jadpo`:

```jadpo check project=bot-protection file=shared/providers/acme_shield/v1/resources/siteverify.jadpo
public resource siteverify {
    verify: {
        method: HttpMethod.post
        path: "/siteverify"
        input: VerifyRequest
        output: TokenVerdict
        changes: false
        source: PackageSource.written
    }
}
```

`types/verify_request.jadpo` and `types/token_verdict.jadpo`:

```jadpo check project=bot-protection file=shared/providers/acme_shield/v1/types/verify_request.jadpo
/// A token to check.
public type VerifyRequest = Object {
    response: Text {
        personal: none
    }
    remoteip: Text? {
        personal: PersonalData.online
    }
    sitekey: Text {
        personal: none
    }
}
```

```jadpo check project=bot-protection file=shared/providers/acme_shield/v1/types/token_verdict.jadpo
/// Whether the token passed, and how likely its sender is a person.
public type TokenVerdict = Object {
    token_valid: Bool
    score: Decimal?
}
```

`provides/bot_check.jadpo`:

```jadpo check project=bot-protection file=shared/providers/acme_shield/v1/provides/bot_check.jadpo
/// Checks each token with the address it came from; a request scoring
/// under the connection's threshold fails.
provide bot_check {
    check: {
        call: siteverify.verify
        input: {
            response: check.token
            remoteip: check.client_address
            sitekey: settings.site_key
        }
        passed: response.token_valid
        score: response.score
        threshold: settings.score_threshold
    }
}
```

- **Jadpo's own public endpoints are checked too,** the magic-link and
  data requests, whenever `bot_check:` names a connection. These are the
  generated features anyone may call to have something sent; no other
  generated route takes the check.
- **The frontend shows the widget.** The token travels in the
  `X-Bot-Check` header, never in the route's input, and is checked
  once the caller is known and before the input is read or anything
  runs, within the request's deadline. A token is used once, so the
  frontend resets its widget after each request. The route's OpenAPI
  operation lists the header and the failure.
- **A failed check** is the built-in failure `bot_check_failed` (403),
  worded from translations like every failure
  ([Failures for client apps](10-configuration-and-time.md#failures-for-client-apps)).
  A request with no token, or one longer than 2,048 characters, fails
  without a call.
- **reCAPTCHA's score** gets a threshold setting on its connection: the
  package names the score in its answer and the setting each connection
  gives, and a request scoring under it fails.
- **An unreachable provider refuses the request,** `unavailable` (503),
  so the check fails closed. Letting requests through while it is down is
  `pass_when_unreachable: true` in `bot_check:`, which needs an
  [acceptance](18-records-and-manifest.md#acceptances),
  `PolicyChange.bot_check_loosened`, listed in the approval report. An
  answer that can't be read, or a connection whose settings are refused,
  is never a pass.
- **Development and tests pass every check** through a local driver,
  and a test can script `bot_check_failed`
  ([Fakes for integrations](13-testing.md#fakes-for-integrations)).
- `bot_check: true` with no `bot_check:` connection is a compile error
  naming the setting to add
  ([`bot_check.settings_invalid`](../errors/bot_check.settings_invalid.md)).

### How a package checks a token

The package maps the check onto one of its operations in
`provides/bot_check.jadpo`, as data, the way
[a package provides any capability](11-integrations.md#how-a-package-provides-a-capability),
as Acme Shield's does above:

- **`input:`** gives the operation's fields: `check.token`, the
  widget's token; `check.client_address`, the address the request
  counts as ([Client addresses](10-configuration-and-time.md#client-addresses)),
  which only a field the provider can go without takes, since it may be
  unknown; `settings.<name>`, a setting the package declares; or a value
  written there.
- **`passed:`** names the `Bool` in the answer that says the token
  passed.
- **`score:` and `threshold:`** are for a provider that scores each
  request: where the score is, and a `Decimal` setting of the package's,
  or a number, it must reach.

A mapping that isn't data, or doesn't match the package's operation, is
[`package.provider_invalid`](../errors/package.provider_invalid.md).
`jadpo package conform <package> bot_check` proves a mapping against the
package's recordings
([Proving a package works](11-integrations.md#proving-a-package-works)).

### Jadpo's bot-check packages

Jadpo writes a package for each of the three widely used providers. Each
sends the connection's secret as the form field `secret`
([A credential in the body](11-integrations.md#a-credential-in-the-body)),
and the connection gives the provider's address in `host:`:

| Package | Address | The connection gives | Decided by |
|---|---|---|---|
| `Turnstile.v0`, Cloudflare Turnstile | `https://challenges.cloudflare.com` | The widget's secret key | Its verdict |
| `Hcaptcha.v1`, hCaptcha | `https://api.hcaptcha.com` | The secret key, and `site_key:`, the site key its widget shows, which each token is checked against | Its verdict |
| `Recaptcha.v1`, Google reCAPTCHA | `https://www.google.com` | The secret key, and `score_threshold:`, the lowest score a v3 token passes with, 0.5 unless given | Its verdict, and a v3 token's score; a v2 token has none |

hCaptcha Enterprise's `score` is a risk, higher for a likelier bot, so
`Hcaptcha.v1` doesn't read it as a score to reach.

```jadpo fragment
// app.jadpo
application {
    connections: {
        captcha: {
            package: Recaptcha.v1
            credential: config.recaptcha_secret
            host: config.recaptcha_address
            score_threshold: 0.7
        }
    }
    bot_check: {
        connection: captcha
    }
}

// config.jadpo
config {
    recaptcha_address: Url {
        default: "https://www.google.com"
    }
    recaptcha_secret: Text {
        secret: true
    }
}
```

> The three packages are held with Jadpo's tests until each has a
> repository of its own under jadpo-dev and is on the registry.

## Outgoing webhooks
<!-- topic: outgoing-webhooks -->

Outgoing webhooks let your app's customers receive its events at an
address of their own. They are built on `publishing`
([Where events travel](12-jobs-and-events.md#where-events-travel)): a
customer registers an address, and the public events you choose are
delivered to it, typed from the event, signed and retried.

The customers' addresses can't be listed as connections, so outgoing
webhooks get one network exception, owned by the runtime. Its guards are
fixed:

- HTTPS only;
- no private, loopback or link-local addresses, checked on the resolved
  address at every attempt;
- no redirects followed.

The exception is listed once in the network report
([The network report](11-integrations.md#the-network-report)). Nothing
else in your app, a package included, can reach an address that isn't a
declared connection.

Publishing to one address the operator gives, a connection with `driver:
Driver.webhook`, is built too: each chosen event is posted to it, typed
from the event, signed and retried
([Publishing events outward](12-jobs-and-events.md#publishing-events-outward)).
That address is a declared connection, listed in the network report as any
connection is, so it needs no exception. Receiving a webhook is
[Receive a webhook](../guides/17-receive-a-webhook.md).

### Addresses customers register

The customer's entity lists, in `webhooks:`, the events its records'
addresses receive. Here each stall on a market hears of the orders placed
with it, at the addresses its trader registers, and each trader hears of
their own payouts at addresses of their own:

`app.jadpo`:

```jadpo check project=outgoing-webhooks file=app.jadpo
use market/entities { Trader }

application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
    }
    events: {
        store: main
    }
    field_encryption_key: config.field_encryption_key
}

principal {
    user: {
        subject: Trader.handle
    }
}
```

`config.jadpo`:

```jadpo check project=outgoing-webhooks file=config.jadpo
config {
    /// What each webhook address's secret is kept sealed with.
    field_encryption_key: EncryptionKey
    main_url: PostgresUrl
}
```

`domains/market/entities/trader.jadpo`:

```jadpo check project=outgoing-webhooks file=domains/market/entities/trader.jadpo
use market/events { PayoutSent }

/// Someone who trades on the market, whose own systems hear of their
/// payouts.
public entity Trader {
    id: Uuid
    handle: Text {
        min_length: 3
        max_length: 40
        unique: true
    }

    webhooks: {
        events: [PayoutSent]
    }

    policy: {
        create: [Access.public]
        read: [id]
        update: [id]
    }
}
```

`domains/market/entities/stall.jadpo`:

```jadpo check project=outgoing-webhooks file=domains/market/entities/stall.jadpo
use market/entities { Trader }
use market/events { OrderPlaced }

/// A trader's stall, whose own systems hear of each order placed with it.
public entity Stall {
    id: Uuid
    owner_id: Trader.id {
        on_delete: OnDelete.restricted
    }
    name: Text {
        max_length: 60
    }

    webhooks: {
        events: [OrderPlaced]
    }

    policy: {
        create: [owner_id]
        read: [owner_id]
        update: [owner_id]
    }
}
```

`domains/market/events/order_placed.jadpo`:

```jadpo check project=outgoing-webhooks file=domains/market/events/order_placed.jadpo
use market/entities { Stall }

/// An order was placed with a stall.
public type OrderPlaced = Event {
    wire_name: "order.placed"
    stall_id: Stall.id
    reference: Text {
        max_length: 20
    }
    ordered_at: Instant
}
```

`domains/market/events/payout_sent.jadpo`:

```jadpo check project=outgoing-webhooks file=domains/market/events/payout_sent.jadpo
use market/entities { Trader }

/// A trader was paid what their stalls took.
public type PayoutSent = Event {
    wire_name: "payout.sent"
    trader_id: Trader.id
    paid_at: Instant
}
```

`domains/market/types/new_webhook.jadpo`:

```jadpo check project=outgoing-webhooks file=domains/market/types/new_webhook.jadpo
use market/entities { Stall }

/// Where a stall wants its orders sent.
type NewWebhook = Input {
    stall_id: Stall.id
    address: Url
}
```

`domains/market/types/webhook_added.jadpo`:

```jadpo check project=outgoing-webhooks file=domains/market/types/webhook_added.jadpo
/// A new address's secret, which its receiver checks each event with.
type WebhookAdded = Output {
    signing_secret: WebhookSecret
}
```

`domains/market/actions/add_webhook.jadpo`:

```jadpo check project=outgoing-webhooks file=domains/market/actions/add_webhook.jadpo
use market/entities { Stall }
use market/types { NewWebhook, WebhookAdded }

/// Registers an address a stall's orders are sent to, and gives its
/// secret, the one time anyone sees it.
action add_webhook(input: NewWebhook) -> WebhookAdded {
    return WebhookAdded {
        signing_secret: Stall.register_webhook(input.stall_id, input.address)
    }
}
```

```jadpo check project=outgoing-webhooks file=domains/market/types/webhook_list.jadpo hidden
/// A stall's addresses, never their secrets.
type WebhookList = Output {
    on_file: List<RegisteredWebhook>
}
```

```jadpo check project=outgoing-webhooks file=domains/market/types/stall_view.jadpo hidden
use market/entities { Stall }

/// A stall.
type StallView = Output {
    pick: [Stall.id, Stall.name]
}
```

```jadpo check project=outgoing-webhooks file=domains/market/types/trader_view.jadpo hidden
use market/entities { Trader }

/// A trader.
type TraderView = Output {
    pick: [Trader.id, Trader.handle]
}
```

```jadpo check project=outgoing-webhooks file=domains/market/failures/handle_taken.jadpo hidden
/// Another trader has the handle.
type HandleTaken = Failure {
    kind: FailureKind.conflict
    message: "That handle is taken."
}
```

```jadpo check project=outgoing-webhooks file=domains/market/actions/join_market.jadpo hidden
use market/entities { Trader }
use market/types { TraderView }
use market/failures { HandleTaken }

/// Signs a trader up.
action join_market(handle: Trader.handle) fails HandleTaken -> TraderView {
    var trader: Trader = attempt Trader.create {
        set: {
            handle: handle
        }
        conflict: {
            Trader.handle: HandleTaken
        }
    }
    return TraderView {
        id: trader.id
        handle: trader.handle
    }
}
```

```jadpo check project=outgoing-webhooks file=domains/market/actions/open_stall.jadpo hidden
use market/entities { Stall }
use market/types { StallView }

/// Opens a stall for the trader calling.
action open_stall(name: Stall.name, owner: Principal.user) -> StallView {
    var stall: Stall = Stall.create {
        set: {
            owner_id: owner.id
            name: name
        }
    }
    return StallView {
        id: stall.id
        name: stall.name
    }
}
```

```jadpo check project=outgoing-webhooks file=domains/market/actions/list_webhooks.jadpo hidden
use market/entities { Stall }
use market/types { WebhookList }

/// A stall's addresses.
action list_webhooks(stall_id: Stall.id) -> WebhookList {
    return WebhookList {
        on_file: Stall.webhooks(stall_id)
    }
}
```

```jadpo check project=outgoing-webhooks file=domains/market/actions/pay_trader.jadpo hidden
use market/entities { Trader }
use market/events { PayoutSent }

/// Pays a trader, whose addresses hear of it.
action pay_trader(trader_id: Trader.id) -> Unit {
    emit PayoutSent {
        trader_id: trader_id
        paid_at: clock.now
    }
}
```

```jadpo check project=outgoing-webhooks file=domains/market/actions/place_order.jadpo hidden migrate=initial
use market/entities { Stall }
use market/events { OrderPlaced }

/// Places an order with a stall, which its addresses hear of.
action place_order(stall_id: Stall.id, reference: OrderPlaced.reference) -> Unit {
    emit OrderPlaced {
        stall_id: stall_id
        reference: reference
        ordered_at: clock.now
    }
}
```

A test registers an address and places an order. The order is delivered
to the address once its action commits, and a test's host catches it, so
nothing leaves the machine:

```jadpo check project=outgoing-webhooks file=domains/market/actions/add_webhook.test.jadpo
use market/entities { Trader }
use market/types { NewWebhook, StallView, TraderView, WebhookAdded, WebhookList }
use market/actions { join_market, list_webhooks, open_stall, place_order }

test "a stall's address is registered and hears of its orders" {
    var trader_view: TraderView = attempt join_market("corner-books")
    var trader: Trader = attempt Trader.get(trader_view.id)
    var corner_stall: StallView = open_stall("Corner Books", Principal.user(trader))
    var fresh_hook: WebhookAdded = add_webhook(
        NewWebhook {
            stall_id: corner_stall.id
            address: "https://hooks.corner-books.example/orders"
        }
    )
    assert text.starts_with(fresh_hook.signing_secret, "whsec_")
    var on_record: WebhookList = list_webhooks(corner_stall.id)
    assert list.count(on_record.on_file) == 1
    place_order(corner_stall.id, "A-1001")
}
```

- **Which events.** Each one `webhooks:` lists is a `public` event of
  one of your domains, as `publishing:`'s are, since it becomes each
  customer's contract, holding no `File` or `FileContents`, and named
  outside by its `wire_name:` or its domain and name, no two alike. It
  has exactly one field typed `<Entity>.id`, here `stall_id: Stall.id`,
  which names the record whose addresses receive it, so an event never
  reaches another customer's address. An event with no such field, with
  two, or with one that may be `none`, is
  [`publishing.invalid`](../errors/publishing.invalid.md).
- **More than one entity.** The records of each entity whose `webhooks:`
  lists events register addresses of their own, here a `Stall`'s and a
  `Trader`'s, and each entity's events name a record of that entity: an
  `OrderPlaced` reaches only its stall's addresses, a `PayoutSent` only
  its trader's. An event two entities both list, naming a record of each
  in a field of its own, goes to both records' addresses, each delivery
  apart. Each entity's operations reach only its own records' addresses:
  `Trader.remove_webhook` given a stall's address removes nothing.
- **The operations.** Jadpo keeps the addresses, as it keeps a service's
  keys, and generates three operations on each such entity to register,
  list and remove them: `Stall.register_webhook(stall_id, url)`,
  `Stall.webhooks(stall_id)` and `Stall.remove_webhook(webhook_id)`
  ([Service credentials](08-identity.md#service-credentials)). Only an
  action calls them (`type.auth_sessions_context`), and each is limited
  by the record's grants, as a key's are.
- **`register_webhook(id, url)`** takes the record's `id` and a `Url`,
  and needs the record's `update` grant, `not_permitted` otherwise. It
  keeps the address in the action's transaction and gives its own
  Standard Webhooks secret as a `WebhookSecret`: `whsec_` and the Base64
  of 32 random bytes, text an `Output` can send. The secret is shown
  once: the response that carries it is never kept for an idempotent
  repeat, and a `WebhookSecret` can't be stored in an entity
  (`type.auth_credential_stored`). An address that isn't HTTPS to a public
  host is the built-in `webhook_address_invalid` (`invalid_value`, 422):
  `localhost`, an IPv4 or IPv6 address that is private, loopback,
  link-local or otherwise not public, one written other than in its usual
  form (`127.1`), a user name or password, a fragment, or more than 2,048
  bytes. A record has at most ten addresses, and an eleventh is
  `webhook_addresses_full` (`conflict`, 409). Both pass through an action
  without being listed in its `fails`, as sign-in's do.
- **`webhooks(id)`** lists the record's addresses, oldest first, as
  `RegisteredWebhook`s, which code reads `id`, `url` and `registered_at`
  from, never the secret, when the caller may `read` the record; for any
  other, the list is empty. On the wire each is an object of those three
  fields.
- **`remove_webhook(webhook_id)`** deletes one by its `id`, with its
  record's `update` grant; an `id` no address has removes nothing. A
  customer moves to a new secret by registering the address again and
  removing the old one once its receiver has the new secret. Until then
  the address is sent each event twice, each signed with its own secret,
  under the same id.
- **The secret is kept sealed.** Signing needs the secret back, and a
  verifier, as a key's is, can't sign, so each secret is sealed with the
  application's `field_encryption_key:`
  ([Encrypted fields](15-personal-data.md#encrypted-fields)), bound to
  its address, in the `jadpo_webhook_addresses` system table of the
  entity's store. An app with `webhooks:` names a key, or it is
  [`data.field_encryption_key_required`](../errors/data.field_encryption_key_required.md).
  The key's re-seal moves the secrets to a new key with the sealed
  fields, and `jadpo config rotation` counts them as `Stall.webhooks`. A
  secret is never logged, listed or handed to the call that sends: each
  attempt opens it, signs the event, and hands on only the signed post.
- **What is sent.** What a `Driver.webhook` connection sends
  ([Publishing events outward](12-jobs-and-events.md#publishing-events-outward)):
  a `POST` of `{"id": "…", "type": "order.placed", "data": {…}}`, signed
  as Standard Webhooks signs, with `webhook-id` the event's id,
  `webhook-timestamp` the time it is sent and `webhook-signature` under
  the address's own secret. It carries no `traceparent`, since a
  customer's address is never another app of the installation
  ([Jadpo's own calls to the apps it trusts](#jadpos-own-calls-to-the-apps-it-trusts)).
  A Jadpo app receives it with `SignatureScheme.standard_webhooks` and
  the secret it was given.
- **Delivered to each address.** Each event's delivery reads the
  addresses its record has as it is tried, and posts to each in turn, at
  least once, tried as a subscriber's is: 10 attempts within 24 hours. An
  address that answers `2xx` has it, and a retry posts only to the
  others, under the same id. Each answer is read as a `Driver.webhook`'s:
  a `408`, a `429`, a `5xx` or no answer is tried again; a redirect, a
  `401`, a `403` or an address the guards refuse is `misconfigured`; any
  other refusal is `refused`. The delivery is tried again while any
  address's answer is worth it, and otherwise ends as the first refusal
  says, waiting in `jadpo deliveries` for an operator, so one address
  that can't take an event never stops the others getting it. No
  circuit breaker holds them, since one customer's address that can't be
  reached says nothing of another's. A record that is gone, or has no
  addresses, is sent nothing.
- **The guards, at every attempt.** Each attempt looks the address's
  host up again and connects only to a public address it gives, so a
  name that resolves somewhere private by then, as rebinding a name
  does, is refused before anything is sent. The connection is HTTPS with
  its certificate checked, and a redirect is an answer, never followed.
  Natively this is the runtime's own outward client; on Workers, the
  same checks of the address as written, and the platform's strictly
  public `fetch`, which the generated Wrangler file turns on.
- **Reports.** The network report lists the exception as
  `outgoing_webhooks`, once for each entity whose records register
  addresses: the addresses a `Stall` registers, and those a `Trader`
  registers. Each is kept in `network.jadpo_record`, so the change that
  adds `webhooks:` to an entity needs
  `outgoing_webhooks: NetworkChange.host_added`
  ([Acceptances](18-records-and-manifest.md#acceptances)). Personal data
  in an event leaves through `outgoing_webhooks`, which can't be asked to
  erase it, so the [personal-data report](15-personal-data.md) lists it
  there and it needs an `ErasureNotPossible` acceptance. Each API's
  OpenAPI document lists the events in `x-jadpo-events`. No connection
  may be called `outgoing_webhooks`.
- **In development and tests nothing leaves.** `jadpo dev` logs each
  event in place of sending it, `… publish order.placed ✓ logged to
  outgoing_webhooks`, and a test's host catches it.

## What isn't built in
<!-- topic: not-built-in -->

Some features other frameworks offer aren't part of Jadpo, because the
compiler gains little by knowing about them. You build them from your
app's own data and packages, or they come later:

| Feature | Why not, or not yet |
|---|---|
| Live queries | Not in Jadpo. A live stream of every change to a query's results would have to apply policy again to every change, for every subscriber, as of that change. Push the change yourself instead: the action that makes it sends a message to a [channel](12-jobs-and-events.md#channels), held to what every subscriber may read, such as "project 7 changed", and the client reads what changed through a route, sending the revision header so a cache doesn't hide its own writes ([Write revisions](07-http.md#write-revisions)) |
| Generated admin screens | Not in Jadpo. It makes backends, not interfaces, and a screen that may change any record is the hole policy exists to close. Staff use routes their roles grant, from the app's own frontend, and operators use `jadpo` commands ([The `jadpo` command](14-tooling.md#the-jadpo-command)) |
| Payments | Money moves at the provider, so an integration plus [webhooks](07-http.md#webhooks) ([External services](11-integrations.md)) is the right shape, and the compiler gains nothing more |
| Content management | Content is application data |
| Product analytics | Events and metrics above feed whichever tool a team uses |
| Quotas and plan limits | A plan's limits are application data, checked by an action; counting uses [counters](06-reads-and-writes.md#counters-and-other-one-step-updates) or a [total the runtime keeps](05-data.md#totals-the-runtime-keeps), whose bound holds a fixed limit however many requests race |
| Background job dashboards | Already the operator commands ([Commands for background work](14-tooling.md#commands-for-background-work)) |

### Why each service is built in

This is why each is here and where you set it up.
[Built-in services](#built-in-services) says how much of each works today.

| Feature | Native? | Why | Where it lives |
|---|---|---|---|
| Feature flags | Yes | Misspelt flags are errors; both branches tested; expired flags reported; one-step removal | Root `flags.jadpo`; read as `flags.name`; state in the app's database, not a capability |
| Rate limits | Yes | The route knows the caller; 429 is already a failure kind; limits appear in OpenAPI | `rate_limit:` on an API or route; counted in each server's memory, or Cloudflare's binding on Workers |
| Files | Yes, through the `files` capability | Size and type checked; policy and erasure reach the bytes | `File` fields; a `files` connection in `app.jadpo`: the disk driver, on native, or the S3 driver |
| Audit trail | Yes | The compiler sees every write and its caller | `audit:` section on an entity; `AuditEntryRecorded` when something listens |
| Telemetry | Yes, with one settings section | Every route, query, action, job and provider call is known | `telemetry:` in `application { }`; custom metrics in a domain's `monitoring.jadpo` |
| Path IDs and monitoring thresholds | Yes | Every path is known, so it can be named, sampled and given limits | Generated runtime; a monitoring file per domain |
| Caches | Yes ([Caches](05-data.md#caches)) | What may be cached, and what never is, is the language's | Redis-compatible connections; [Cache drivers and what a cache may hold](#cache-drivers-and-what-a-cache-may-hold) |
| Email | Yes, through the `email` capability | Templates typed against translations; delivered after commit; any provider without code changes | `type X = EmailMessage` in `emails/`; an `email` connection in `app.jadpo` |
| Documents | Yes, through the `documents` capability | Templates typed and translated as email's; rendered in subscribers | `type X = Document` in `documents/`; a `documents:` connection in `app.jadpo` |
| Search | Yes, through the `search` capability | Index, query and migration generated from one declaration; results always pass policy | `search:` section on an entity; PostgreSQL |
| Bot protection | Yes, through the `bot_check` capability | Jadpo's own public endpoints need it; the token never enters a route's input | `bot_check:` in `application { }`, `bot_check: true` on a route or feature |
| Outgoing webhooks | Yes | Payloads typed from events; signing and retries generated; one guarded network exception | `publishing:` in `application { }`, through a `Driver.webhook` connection; the addresses customers register, `webhooks:` on the customer's entity |
| Field encryption | Yes | Encrypted fields kept out of logs, indexes and filters | [Encrypted fields](15-personal-data.md#encrypted-fields) |
| Realtime messages | Yes, as part of HTTP | Sign-in and policy are checked when a socket opens and for each message; a channel's messages hold only what every subscriber may read | `WEBSOCKET` routes ([WebSockets](07-http.md#websockets)) and channels in a domain's `channels/` ([Channels](12-jobs-and-events.md#channels)) |
| Matter devices | Yes, through `Driver.matter`, natively | A device's attributes are typed as the app's own values; every command passes policy and is logged; each device's certificates are checked before it joins; no hub or other program between the app and its devices | A `Driver.matter` connection in `app.jadpo` with a `Matter.Fabric` setting; devices in the events store ([Matter devices](11-integrations.md#matter-devices)) |
| Admin screens, payments, CMS, analytics, quotas, media transformations | No, or later | The compiler gains little, or the feature is not a backend's | Not built in; media services (Cloudinary, Uploadcare) are ordinary packages |

## Rate limits on Workers
<!-- topic: rate-limits-on-workers -->

A Worker's instances share no memory, so on Cloudflare Workers your rate
limits need a store that every instance can reach. This topic is how
that store works ([Rate limits](#rate-limits) has the limits themselves).

### Choosing the store

`rate_limits: { store: }` in `application { }` names one connection,
with `Driver.redis` or `Driver.cloudflare_rate_limits`, and nothing else
(`rate_limits.store_invalid`).

A deployable built for Workers that serves an API needs a store
(`rate_limits.store_required`). One that serves no API has no routes to
limit, and counts the requests it refuses beside its health checks in
its own memory.

### Cloudflare's binding: `Driver.cloudflare_rate_limits`

`Driver.cloudflare_rate_limits` runs only on Workers, so a native
deployable that serves an API with that store is refused
(`deployable.target_unsupported`), naming Redis. Its `namespace:` is a
whole number of at least 1.

- **One binding for each limit.** A binding counts one limit over one
  window, so each limit your app counts is a binding of its own. It is
  named for the connection and the limit, such as `LIMITS_120_PER_60S`,
  and numbered from `namespace:` in order of window and then of
  requests. `jadpo build` writes each into the Wrangler file as
  `ratelimits: [{ name, namespace_id, simple: { limit, period } }]`.
  Adding a limit can renumber the ones after it, which loses at most a
  window's counts, and those are harmless to lose.
- **Windows** of 10 and 60 seconds. The default limits are a minute's
  (600 for a signed-in caller, 120 for an address). A route or an API that
  writes any other window is refused where it wrote it
  (`rate_limits.window_unsupported`).
- **A deployable's bindings.** Each is numbered from every limit the app
  writes, so a limit has the same namespace in every deployable, and a deployable's
  Wrangler file names only those its own routes count.
- **`Retry-After`** is the window's whole length, since the binding says
  only whether a request is within the limit, not when its window ends.

### What the binding promises

Treat a limit in this binding as rough: it refuses a client that keeps on
asking, but well past the number you wrote. Here is what it did, measured once, from one location (London, LHR), on 2026-11-04, with one client and no other traffic on the account:

| Limit | What happened |
|---|---|
| 5 in 10 seconds, one request after another | 24 passed before the first 429 |
| 10 in 60 seconds, one after another | 49 passed before the first 429 |
| 120 in 60 seconds, one after another | 200 passed with none refused, when the check stopped |
| 5 in 10 seconds, 60 sent at once | 44 passed, 16 refused |

Once its window had passed, the 5-in-10-seconds route answered again. Each
429 gave the window's length in `Retry-After`. Those are one run's numbers,
not a promise: they show how far past a limit a client can get, and it may
differ elsewhere and under other traffic. The windows and the Wrangler
entries aren't yet checked against the real edge in the gate: the workerd
pinned in `tools/fixtures/workers/` has no binding of its own, and its types
give only `limit({ key })` and `success`.

Cloudflare documents the binding as approximate, and these are its other
terms. A limit on Workers is only as strong as this:

- **Per location.** Cloudflare says each of its locations keeps its own count,
  and they don't add up to one worldwide limit, so `requests: 5` applies
  roughly in each location a client's requests reach. This hasn't been
  measured from a second location.
- **Approximate.** Each check reads a count kept where the Worker runs, and
  counts update in the background, so requests pass the limit, as the table
  shows. It isn't an accounting system. Cloudflare's own answer for a strict
  limit is a limiter on a Durable Object, which Jadpo doesn't build, so a limit
  that must hold is kept in your app's data, in its database.
- **An address can be many people.** Cloudflare warns against keying a limit
  on an address, since many users can share one on mobile networks. Prefer
  `RateLimitKey.caller` where callers sign in, and don't set a limit by
  address so low that a shared address trips it.
- **A namespace id is the whole account's.** Cloudflare says two bindings with
  one `namespace_id` share their counts for a key, across Workers, but two
  deployables of one app didn't in a single measurement (LHR, 2026-11-04):
  three times, one was refused after 87, 81 and 10 requests at 10 in 60
  seconds and the other then answered three requests. Don't rely on either
  behaviour. Give another app in the account a `namespace:` far enough from
  this one's that its numbers don't meet them.

So use the binding to shed abuse, not to enforce a total
([What a limit doesn't promise](#what-a-limit-doesnt-promise)).

### When the binding can't be asked

- **Falling back.** If the Worker hasn't got the binding, or the binding
  throws or rejects, the request is counted in the isolate's own memory,
  so no request fails for it.
- **Not waited for.** A binding that hasn't answered within 500 ms isn't
  waited for: the request is counted in the isolate's memory, as for one
  that throws. The binding answers from a count kept where the Worker
  runs, so one slower than that is in trouble, and a request isn't held
  up by it.
- **Logged once.** Each binding that can't be asked is logged once for
  each isolate, as `rate_limits.fallback`, with the binding's name and
  why (`missing`, `failed` or `timed_out`), never a key. An operator sees
  that a Wrangler file lost its bindings, without a log line for every
  request.

### A Redis store on Workers

A deployable built for Workers whose store is Redis counts there from every
instance and every Cloudflare location, in one count, over any window from a
second to a day, as a native server does. Choose it over the binding when a
limit must hold across locations, or count a window the binding can't.

A Worker's sockets belong to the request that opened them, so each request
opens its own connection to Redis over `connect()`, which costs a round trip,
and a TLS handshake for `rediss://`, before the count. A Redis close to where
the Worker runs keeps that short. When the store can't count, the instance
counts in its own memory ([When it can't count](#when-it-cant-count)).

## The Redis driver
<!-- topic: the-redis-driver -->

`driver: Driver.redis` reaches any Redis-compatible service, natively and on
Workers. Its one setting is `url:`, read from a `RedisUrl` setting, which is
always secret
([Connection types](10-configuration-and-time.md#connection-types));
[Where the counts are kept](#where-the-counts-are-kept-rate_limits--store-)
shows one. It counts rate limits, keeps caches
([Caches](05-data.md#caches)) and keeps entities in Redis
([Entities in Redis](05-data.md#entities-in-redis)).

### The address

- **`rediss://` is TLS from the first byte**, the server's certificate checked
  for the address's host against Mozilla's roots natively and the platform's
  on Workers. `redis://` is plain TCP, for a server on a private network or on
  this machine.
- **A user and a password sign in**, and a database number after the host
  chooses that database, both written before anything else on each
  connection. The port is 6379 unless the address gives another.
- **What the driver can't read** leaves the connection unbuilt, so none of
  it is quietly ignored: options after `?`, which it reads none of, and a user
  with no password. The deployable's `runtime.started` line names the
  connection and why, never the address, and its rate limits are counted in
  memory.
- **One server.** The driver talks to one server, so a cluster that shards
  keys across servers, such as Redis Cluster or ElastiCache with cluster mode
  on, isn't one it can use.

There are no presets: each service is the driver with its own address.

| Service | `url:` |
|---|---|
| Upstash | `rediss://default:<password>@<endpoint>:6379`, the database's TLS address |
| Amazon ElastiCache, cluster mode off | `rediss://:<auth token>@<primary endpoint>:6379`, with encryption in transit on |
| Redis or Valkey you run | `rediss://<user>:<password>@<host>:6379/<database>`, or `redis://` on a private network |
| This machine | `redis://localhost:6379` |

### How a count is kept

Each count is one key, `jadpo:rate_limit:` and a hash of what it counts, never
the address or the user's id as written. One transaction starts the key's
window when it isn't there, adds the request and reads how long the window has
left, so the servers share one window, timed by Redis's clock, and a refused
client's `Retry-After` is what is left of it. The key expires with its window.

Every app's keys start the same way, so two apps counting in one database share
their counts. Give each app a database of its own, `/1` or `/2` at the end of
its address, or a Redis of its own where the service has one database.

Natively each of a server's workers keeps one connection, opened when it first
counts and again once it breaks, and each request's count is written to it as
it comes, the answers read back in order. On Workers each request opens its
own ([A Redis store on Workers](#a-redis-store-on-workers)).

### How a cache is kept

Each entry is one key, `jadpo:cache:entry:` and 32 hex digits of a hash of
the query, the caller and the arguments, expiring with its `keep:`. A
record cache's copy is one too, hashed from its entity and the record's
`id` alone, since one copy serves every caller. Each tag has a
generation, `jadpo:cache:generation:<tag>`, and a set of the entries
listed under it, `jadpo:cache:entries:<tag>`, kept a day and a minute
after its latest entry. A tag is an entity, `Product`, for the entries
that read it whole; and, for the entries kept apart by values
([What a change clears](05-data.md#what-a-change-clears)), a value's,
`Product:category_id=` and 32 hex digits of a hash of the value, the
entity's whole, `Product:*`, and the fields', `Product:category_id`,
which moves with the entity's own on each change that knows its values.

A read is one `MGET` of the generations and the entry, and one more of
the tenants' generations for an entry kept apart by tenant. Keeping an
entry is one transaction (`SET` with `PX`, and `SADD` and `PEXPIRE` for
each tag it is listed under), with the generations read again in the
same write. A clear is one transaction of `INCR`, `SMEMBERS` and `DEL`
for each tag, then a `DEL` of the entries the sets named. A cache that
doesn't answer within a second, refuses or breaks is left alone for 10
seconds, its reads going to the database, and logged once as
`caches.fallback`, never with a key. Two apps sharing a database share
their caches' generations, so give each a database of its own.

### How an entity is kept

An entity in Redis ([Entities in Redis](05-data.md#entities-in-redis))
keeps each record under `jadpo:entity:<table>:record:<id>`, as one JSON
value, `{"revision":3,"expires":...,"record":{...}}`: the revision Jadpo
keeps on it, when it expires by the app's clock, and the record as the
API's JSON. It expires `expires_after:` after its last write. Each unique
field's value has a key holding the record's `id`,
`jadpo:entity:<table>:unique:<field>:` and 32 hex digits of a hash of the
value, never the value as written. Each indexed field's value has two
sorted sets, `…:index:<field>:<hash>` of the records' ids, which a page
reads in order, and `…:expiry:<field>:<hash>` of when each expires,
which a count reads.

A read by `id` is one `MGET`, and a read by a unique field two. A page is
one script, run with `EVAL`, that takes the expired ids out of the sets
and gives the next ids with their records. A count is one `ZCOUNT`. An
action's writes commit as one more script, which checks every record's
revision and every unique value it takes, then makes every change, so
no other command comes between. The scripts are Lua, which Redis, Valkey,
Upstash and ElastiCache all run.

A store that can't answer fails the read or write `unavailable`, since a
record in Redis has no other copy to fall back to.

### When it can't count

A count that hasn't answered within a second, opening the connection included,
isn't waited for, and nor is one the store refuses, such as a wrong password,
or one whose connection breaks. The server, or the Worker's instance, counts
that request in its own memory, and every request after it for 10 seconds
without asking, then asks again. No request fails for it.

Each time the store stops answering is logged once, as `rate_limits.fallback`,
with the connection, why (`unreachable`, `timed_out` or `failed`) and what that
means, never a key. `GET /health/ready` doesn't ask Redis, as it doesn't ask a
cache. `jadpo dev` counts in its own memory whatever the store, since it is one
server, and a route test counts nothing
([What a client sees](#what-a-client-sees)).

## The dev inbox and the health score
<!-- topic: the-dev-inbox-and-the-health-score -->

`jadpo dev` keeps every email your app sends in a local inbox, and
scores each one for the common mistakes that send mail to spam. This
topic is how the inbox, its commands and the score work
([Email](#email) has the overview).

### One catcher, kept on disk

`jadpo dev` gives the connection `email:` names the same catching driver
a test's host gives it, so each message is handed over whole, a mail
package's included. Each is kept in `build/dev/inbox/` as a JSON file,
with its attachments' bytes beside it, written whole and then renamed.
`jadpo email` reads the inbox from another terminal, while `jadpo dev`
runs or after.

The last 200 mails are kept. Their ids are `mail_<n>`, and an id is
never given twice, even after `jadpo email clear`. A mail package's
other operations still go to its fake. An SMTP connection's settings
that nothing gives get stand-ins, as a provider's do, since its server
is never reached.

### Codes and links only in the inbox

A mail is kept whole, its sign-in link and code included, because
development needs them. `jadpo dev`'s line for a caught mail names its
id, its email and its address, never its subject or its words, and the
call log never sees it.

### The inbox page

`jadpo dev` serves the page on `127.0.0.1`, on the port after the app's,
or on one the system chooses when that is taken. Its address is on the
ready screen once the app sends mail, and it answers only requests
addressed to `localhost`. The page is read-only, as the console is
([The developer console](17-debugging-and-review.md#the-developer-console-and-the-application-graph)).

It lists the mail newest first. The mail you choose is shown with its
HTML in a sandboxed frame on white, its links opening a new tab, then
its text, its links numbered with the `jadpo email open` command for
each, its attachments and its health. It looks for new mail every two
seconds. It shows the trace that sent each mail as the command that
shows it, `jadpo trace <trace id>`, with a button that copies it, and
`jadpo email show` gives the same
([The request timeline in `jadpo dev`](17-debugging-and-review.md#the-request-timeline-in-jadpo-dev)).
The page links to no trace of its own until the developer console has one.

### `jadpo email`

- `list`, the default, shows the mail oldest first, and `--to` narrows
  it.
- `show <id>` shows the text part, or the HTML with `--html` or when
  there is no text.
- `links <id>` lists the links, numbered from 1.
- `open <id> <link>` opens a link, by number or written out, in
  `$BROWSER` or the system's opener. It opens only `http://` and
  `https://` links.
- `clear` empties the inbox.

An id is written `mail_3` or `3`.

### The score's checks

The score runs eight checks. Each gives the same answer every time, and
each comes with its fix:

1. No plain-text part beside the HTML.
2. Images with fewer than 20 characters of text.
3. HTML that doesn't parse cleanly: an end tag that closes nothing or
   closes another element first, an element never closed (other than
   those HTML lets a writer leave open), or a tag never finished.
4. A link that isn't absolute `https://`. This covers every `href` and
   every web address in the text. `mailto:`, `tel:` and `sms:` pass, and
   in the dev inbox so do links to this machine.
5. A link through a shared shortener, from a fixed list.
6. A subject of four or more letters that have a case, none of them
   lower case.
7. HTML over 102 KB.
8. Bulk mail without a working one-click unsubscribe
   ([Bulk mail](#bulk-mail)): its `List-Unsubscribe` isn't one `https://`
   address, its `List-Unsubscribe-Post` isn't
   `List-Unsubscribe=One-Click`, or its HTML or text shows no link carrying
   the same token. In the dev inbox a link to this machine passes. A mail
   with neither header isn't bulk mail, and passes.

A score is the problems found and "N of 8 checks pass", with the note
that it can't predict inbox placement.
[SpamAssassin in the health score](#spamassassin-in-the-health-score)
adds SpamAssassin's rules.

### What `jadpo check` scores

`jadpo check` scores what a template's own text answers, as
`email.health_problem`, which you can decline on the email's or
partial's type:

- an `.html` with no `.txt`;
- a link written out whole, not built inside `{{ }}`, links to this
  machine included;
- the HTML's structure with its `{{ }}` left out, only in a template
  with no `{{ if }}`, since a condition may open an element in one
  branch and close it in another;
- an email's own HTML with images and neither text nor a value written
  as text;
- a template over 102 KB;
- a subject whose words, as a locale writes them, are in capitals.

What a template writes from its fields is scored once it is rendered,
in the dev inbox. One `decline` above the type answers every finding
there, as a decline covers its rule on its declaration
([Keeping code as it is, with a reason](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).

### `jadpo email check-domain`

`jadpo email check-domain` reads the domain you give it. Without one it
reads `email: { from: }`'s: the address written out, or the setting's
value from the environment, `.env.local` or its default. It checks:

- **SPF**, at the domain: one `v=spf1` record, ending `-all` or `~all`,
  its own terms needing at most 10 lookups. `+all` fails, and no record,
  or `?all`, is an alert.
- **DKIM**, at `<selector>._domainkey.<domain>`, only with `--selector`:
  a key with a `p=` that isn't empty.
- **DMARC**, at `_dmarc.<domain>`: one `v=DMARC1` record. `p=quarantine`
  or `p=reject` passes, and `p=none` is an alert.

When `email: { connection: }` names a mail package whose
`provides/email.jadpo` declares `domain:`, the command checks that
provider's own records instead
([How a package provides a capability](11-integrations.md#how-a-package-provides-a-capability)):

- **SPF** where the provider's bounces go, `spf: { at: }` under the
  domain or the domain itself, which must also hold its
  `include:`. Without `spf:`, SPF is checked at the domain as above.
- **DKIM** at each of its `selectors:`: a key, or, with `cname:`, a
  `CNAME` to a name matching it, for a provider that keeps the keys. A
  selector with `*`, which each account has its own of, is checked once
  `--selector` gives one matching it, and is "not checked" until then.
  A `--selector` no pattern takes is checked as any key.
- **Return path** at `return_path: { at: }`, an `MX` or a `CNAME` to a
  host matching its `mx:` or `cname:`.
- **DMARC** as above, then **alignment**: whether mail the provider
  sends passes DMARC. SPF aligns when the return path is the domain or,
  unless the record says `aspf=s`, a name under it; DKIM aligns when the
  provider signs with keys at the domain. Neither aligning fails, since
  DMARC then fails all the provider's mail; `aspf=s` keeping SPF from
  aligning while DKIM does is an alert.

In a name a record points to and in a selector, `*` stands for what
differs by account or region, one or more characters: Resend's return
path is an `MX` to `feedback-smtp.*.amazonses.com`. Each missing or wrong
record's fix names the record to add, its type, where and what it holds,
with `*` to be filled in from the provider's set-up page:

```text
  record       state     at
  SPF          ✓ passes  send.notes.example
  DKIM         ✓ passes  resend._domainkey.notes.example
  return path  ✗ fails   send.notes.example
  DMARC        ✓ passes  _dmarc.notes.example
  alignment    ✓ passes  _dmarc.notes.example

✗ failed  No MX record at `send.notes.example`
  next      Add an MX record at `send.notes.example` pointing to
            `feedback-smtp.*.amazonses.com`, with `*` as Resend's set-up page
            gives it

  provider  Resend's own records, as the `mail` connection's package declares
            them.
  note      Records in place are needed for mail to be trusted, never enough:
            they can't predict whether Gmail, Outlook or any other provider puts
            a mail in the inbox, since each uses its own filters and the
            sender's history.

✗ notes.example  1 failed · 4 passed · Resend's records
```

The screen says whose records it checked: the provider's, the generic
ones for SMTP, the generic ones because the package declares none, or
the generic ones because the project has errors and its provider can't
be read. `--json` gives the provider's name as `provider` and which of
these as `providerRecords`: `checked`, `none`, `undeclared` or `unread`.

The records are asked of the name server `/etc/resolv.conf` names, over
UDP, then over TCP when the answer is cut short, behind a seam its tests
fake. Those lookups are all it sends: the domain goes nowhere else. The
command exits 0 with its verdicts, and `--json` says whether every record
`passed`.

## SpamAssassin in the health score
<!-- topic: spamassassin-in-the-health-score -->

When SpamAssassin is installed on your machine, `jadpo dev` adds its
rules to each mail's health score. Without it, the score is Jadpo's own
eight checks ([The dev inbox and the health score](#the-dev-inbox-and-the-health-score)).

### When it runs

`jadpo dev` hands each mail to `spamassassin` on the `PATH` as it
catches the mail, before keeping it, off the worker's thread. The mail
is as the SMTP driver writes it, with the `Message-ID:` a submission
server adds. What SpamAssassin found is kept with the mail, and a mail
is never scored again.

Jadpo runs only `spamassassin`, never `spamc`, whose daemon's network
tests aren't Jadpo's to switch off. It runs with `-L -t -x` and
`bayes_auto_learn 0`: no network tests, no preferences made and nothing
learnt. A run is given up after 30 seconds. The mail goes to its
standard input only, its standard error is thrown away, and nothing it
read is logged.

### What is kept

Jadpo keeps the last report SpamAssassin prints: its score, the score it
calls spam at, and each rule that matched with its points and
description, the most points first. A line quoting the mail
(`[URIs: …]`) is left out. Decimals stay as SpamAssassin wrote them, as
text in `--json`.

### How it changes the score

A mail SpamAssassin calls spam, its score at or over its threshold, has
one more problem. "N of 8 checks pass" stays Jadpo's own count.
`jadpo email show` and the page's health view list SpamAssassin's rules
after Jadpo's checks, with points over zero in the warning colour. The
score's line and the page's strip name SpamAssassin's verdict. A mail is
called "clean" only when SpamAssassin scored it too.

### When it wasn't run

SpamAssassin may not be installed, the mail may have been caught before
it was run, or there may be no report, because a run failed, was too
slow, or printed a report that couldn't be read. Each case says that
SpamAssassin wasn't run or couldn't score the mail, that its rules
aren't in the score, and what to do. None says the mail is clean.

Jadpo's own tests of this fake SpamAssassin's run, so nothing needs
installing for them.

## Mail packages, partials and `email.sent`
<!-- topic: mail-packages-partials-and-email-sent -->

Partials, `email.sent` in tests and a mail package that fills the `email`
capability each have rules of their own. This topic has them, for when you
write a mail package or a test of your mail surprises you ([Email](#email) has
how to write and send one).

### A partial's locale goes with it

Every `EmailPartial` has `locale:` before its own fields, as every email
has `to:` and `locale:`. The template that includes the partial gives
it, never the include itself: declaring `locale:` on a partial, or
giving it in an include, is refused.

A template includes a partial by its type's name in `lower_snake_case`,
`{{ include button(...) }}`, giving each field once, by name. A field
that may be `none` may be left out. Partials' names are unique in the
app, as emails' are.

### Which partials a template reaches

A template reaches the partials in `shared/emails/` and those in its own
domain's `emails/`. The shared layout reaches only the shared ones.
Another domain's partial is `email.partial_invalid`, its `next:` saying
to move the partial to `shared/emails/`.

### What an include writes

An HTML template includes the partial's `.html`, and a text one its
`.txt`, which must exist. What the partial writes goes in as it is,
since its own values are escaped already. A partial may include others,
but never lead back to itself, directly or through others.

A partial's field that none of its templates reads is
`email.field_unused`. A partial that no template includes isn't
reported. An `EmailMessage` in `shared/emails/` is `layout.wrong_folder`,
because an email is sent by a domain.

### `email.sent` in a test

`email.sent` is a `List<SentEmail>` of the mail caught so far, in the
order it was sent. A `SentEmail` holds:

- `to`, `from` and `subject`;
- `html` and `text`, each a `Text?`;
- `links`: each `href` in the HTML and each `http://` or `https://`
  address in the text, once each, in order;
- `attachments`: their file names;
- `sign_in_token`, a `SignInToken?`, and `sign_in_code`, a
  `SignInCode?`: the sign-in email's link token and code, which a route
  test posts to the confirmation
  ([Sign-in in development and tests](08-identity.md#sign-in-in-development-and-tests)).
  Both are `none` on every other email. Only a host that catches mail
  is handed them, beside the message, so no driver ever sees them.
- `unsubscribe_token`, a `Text?`: a bulk email's unsubscribe token, read
  from its `List-Unsubscribe` header, which a route test posts to `POST
  /email/unsubscribe` ([Bulk mail](#bulk-mail)). It is `none` on
  transactional mail.

A local variable named `email` is read before the namespace, since an
address is often called that. A test that reaches no store reads an
empty list.

### One fake for every connection that fills `email`

A test's host catches the rendered message whole for the connection
`email:` names, a mail package's included. That package's own fake then
doesn't answer the send.

### A mail package's mapping

A mail package fills `email` with a `provides/email.jadpo`, which gives
`send:` (with `call:`, `input:`, `receipt:` and `failures:`) and
`limits: { attachments: }`.

- **`input:`** keys are the names of the operation's input fields. Their
  wire names come from the types, as `provide receiving`'s do
  ([Capabilities](11-integrations.md#capabilities) shows Postmark's wire names).
- **Every part of the message** is given somewhere: `from`, `to`,
  `subject`, `html`, `text`, and the attachments as
  `{ each: message.attachments  as: { } }`, with each one's `item.name`
  and `item.content`. Its media type, `item.content_type`, is optional.
  `html` and `text` go only to fields that may be `none`, the content
  only to `Bytes`, sent in base64, and the rest to text.
- **The unsubscribe headers**, `message.list_unsubscribe` and
  `message.list_unsubscribe_post`, are optional, and go only to fields
  that may be `none`, since only bulk mail has them. A package that maps
  both can be the bulk connection ([Bulk mail](#bulk-mail)).
- **`receipt:`** is optional and names text in the answer. It is read,
  and not kept anywhere yet.
- **`failures:`** maps the operation's failure codes onto
  `EmailFailure.recipient_rejected` or `.message_rejected`. A failure it
  doesn't map ends the delivery as the package's own.
- **`limits:`** is required.

### Attachments within the limit

Through a mail package, each `File` field of an email gives
`max_size:`, and their sum is at most the package's limit
(`email.attachment_limit`). A field of several files, or of a file's bytes,
gives the most its files hold in all: `sheets: List<File> { max_size: 5mb }`. A send whose attachments are larger still is
refused as `message_rejected` before it goes out. Through SMTP, which
declares no limit, `max_size:` is optional.

### The connection

`email:` may name a package connection whose package has
`provides/email.jadpo`. A connection that only `email:` names needs no
`domains:`, since no domain's action calls it. The delivery calls the
operation as any provider call is made, with no key, so a server's error
after the message went out parks it as `outcome_unknown`.

An email without an `.html` or a `.txt`, or an attachment without a
media type, sends the provider's input without that field, rather than
with `null`, which a provider needn't accept.

### Resend

Resend is the second mail connection, through
[one of Jadpo's own packages](11-integrations.md#jadpos-own-packages). As Resend's
documentation gives it (resend.com/docs, "Send Email" and "Errors"):

- It sends with `POST /emails` and `Authorization: Bearer`, giving
  `from`, `to`, `subject`, `html` and `text` (both optional, the text
  made from the HTML when left out), and `attachments` of
  `{ filename, content (base64), content_type? }`.
- An email may be 40 MB once its attachments are in base64, so its limit
  is 30 MB of files.
- Its refusals of the message (`validation_error`,
  `missing_required_field`, `missing_required_parameter`,
  `invalid_attachment`, `invalid_parameter`) are `message_rejected`.
- Its rate and quota limits (`rate_limit_exceeded`,
  `daily_quota_exceeded`, `monthly_quota_exceeded`, all `429`) mean
  nothing was sent, so they are `unavailable` and retried, never a
  failure of the message.
- A refused key (`401`, `403`) is `misconfigured`.

Its connection gives `host:`, `https://api.resend.com`.

## Your own magic-link email
<!-- topic: custom-magic-link-email (was levels-4-and-5-of-the-magic-link-email) -->

Your app can send its own magic-link email instead of Jadpo's, at
level 4 or level 5 of [Built-in emails](#built-in-emails). This topic is
how Jadpo fills and sends it. The checks are on the Identity page
([Magic links](08-identity.md#magic-links)).

### Still one delivery

Whichever level you choose, asking for a link leaves the same outbox
row: `jadpo.MagicLinkEmail`, with the address, the locale and the
request's id. The link and the code are made as it is sent.

- **At level 4** that delivery fills your app's email from them, `to:`
  the address and `locale:` the request's, with `expires_in` worded as
  Jadpo words it. It renders the email as any of your app's emails is
  rendered, in its layout.
- **At level 5** the delivery runs your app's action instead, giving it
  a `MagicLinkRequest`.

A delivery whose request was used, replaced or has expired sends
nothing, at either level.

### Each attempt its own link and code

Your app's action is retried as a subscriber's is, with the default
retries and no `retry:` of its own
([Retries and giving up](12-jobs-and-events.md#retries-and-giving-up)).
Each attempt makes a new link and code, replacing the last, so a message
that went out before a failure can't sign anyone in once a later one
has. An outside call within one attempt is sent again with the same link
and code, as any call is.

### Only the email holds the code

The email `email:` names is never emitted. A `SignInCode` is never kept,
answered, put in a failure or an event, or written as JSON, and
`MagicLinkEmail`'s fields are copied only into an email. What your own
sending does with the link and the code is up to you, as with any value
you send a provider. In development that call is logged with its values,
as every provider call is
([Provider calls in development: `jadpo calls`](17-debugging-and-review.md#provider-calls-in-development-jadpo-calls)).

## Jadpo's own magic-link email
<!-- topic: default-magic-link-email (was jadpo-s-own-magic-link-email) -->

With nothing written, Jadpo sends its own magic-link email, at level 1
of [Built-in emails](#built-in-emails). This topic is how that email is
written and sent.

### Written by the runtime

Jadpo's email has no templates. The runtime writes its HTML and text
from Jadpo's seven email messages, each worded in the email's locale:
your app's rewording first, then Jadpo's. `{app_name}` is the
application's `display_name:`, and `expires_in` is the duration in words
in that locale, such as "15 minutes". Without `locales { }` the email is
in `en_gb`, in Jadpo's wording.

### How it looks

The email is one neutral column at most 480 pixels wide, with inline
styles only and no images or fonts. Colours are left to the reader's
mail client, except the button's: a dark fill, `#1f2937`, under white
text, a contrast of about 15:1. In order, it has the heading, the line
naming the address, the button, and the code line with the six digits
set apart, monospaced, spaced and never wrapped, so they read and copy
easily. The expiry and ignore lines follow, a size smaller. The text
part has the same lines, with the link written out. The whole email is
in the locale's direction: `dir="rtl"` for a right-to-left locale.

### Its layout

With your app's layout, the HTML body goes into `layout.html` as its
`{{ content }}`, and the text into `layout.txt`. Without one, Jadpo's
plain layout is a minimal document: `<!DOCTYPE html>`, the locale's
`lang` and `dir`, and the subject as its title.

### Its delivery

It is delivered by a subscriber of its own, `email jadpo.MagicLinkEmail`,
tried as an email is. Its outbox payload is the address, the locale and
the sign-in request's id, never the link or the code, which are made as
it is sent ([Magic links](08-identity.md#magic-links)).

## Email rules: templates and sending
<!-- topic: email-templates-and-sending -->

An email's templates are checked when you compile and rendered when the
email is sent. This topic has the exact rules for both, for when a template is
refused or a mail doesn't read as you expected ([Email](#email) has how to
write and send one).

### Rendered when it is sent

The outbox keeps an email's fields as its payload: its type's contract
JSON, within the outbox's 64 KB limit
([Limits and runtime faults](12-jobs-and-events.md#limits-and-runtime-faults)).
Its delivery renders it as it is sent: its templates, its subject and
its attachments. A rendered body never fills the outbox, and a retry
renders the same text from the same fields.

### A template is a callable

Each `.html` and `.txt` is read beside its type, as a prompt's text is
([Prompts as files](21-ai.md#prompts-as-files)). The body checker checks
it as a pure callable taking its email's fields, with `to` and `locale`
first, and lowers it to a typed body the executor runs, so its
expressions are Jadpo's own, typed once. The layout's callable takes
`content`, `subject` and `locale`.

### At least one template

An email has an `.html`, a `.txt` or both. These are
`email.template_missing`: an email with neither, a template named after
no email, and a file in `shared/emails/` other than the layout's two.

### What a template may do

A template may use literals, its names and their fields, comparisons,
`and`, `or`, `not`, enum values, translations and `text.format`.
Arithmetic, any other call, building a value, and reading a setting or
a constant are `email.template_not_allowed`. Translations and
`text.format` take the email's locale when `locale:` is left out.

`{{ locale.direction }}` is Jadpo's wording of `TextDirection`
(`jadpo.text_direction`): `ltr` or `rtl`, unless the root translations
file rewords it. `{{ app.display_name }}` is
`application { display_name: }`, plain text on one line.

### What is written out

- A value that may be `none` is refused.
- A number is written by `text.format` in the email's locale.
- An enum is written by its wording.
- `Html` is written as it is in an `.html` template, and refused in a
  `.txt` one.
- Everything else is escaped in HTML: `&`, `<`, `>`, `"` and `'` become
  character references.

### A subject in every locale

An email's entry in its domain's language files is required in every
supported locale that isn't in progress, as a message's wording is
(`translation.wording_missing`, or `translation.file_missing` for a domain
with no language file for that locale). With no `locales { }` there is
nothing to word it for, so `jadpo check` refuses the email
(`translation.locales_required`) rather than leave it to fail when it is
sent.

### A field nothing reads

A field nothing reads is `email.field_unused`, which you can decline.
`to`, `locale` and `File` fields, which are attachments, are never
reported, and a field the subject's wording writes in any locale counts
as read.

### The layout

When the layout exists, it wraps each body: the `.html` in
`layout.html` and the `.txt` in `layout.txt`. You can keep either file
without the other. Without a layout, "Jadpo's plain layout" is the
template's own text, sent as it is.

### `email:`

`email:` names a connection with `driver: Driver.smtp`, or a mail
package's connection that fills `email`. Its `from:` is an `Email`
setting or an address written out. Emitting an email with no `email:` is
`email.connection_required`.

### Its delivery

Each email type has a subscriber of its own, `email <domain>.<Type>`,
tried as a subscriber is by default: 10 attempts within 24 hours. Its
record alone says it went.

The delivery renders the email first, so an email that can't be
rendered is settled as a subscriber's fault is, and nothing is sent.
Then it is marked `sending` and sent with no key. The driver is given
`from`, `to`, `subject`, `html`, `text` and `attachments`: each
attachment's name, media type and bytes, read whole from its store, at
most 10 MB, as `store.read` reads.

### Development and tests

`jadpo test` gives the email connection a driver that catches each
message and answers that it went, so every email is rendered and nothing
leaves your machine. `jadpo dev` catches mail the same way, in the dev
inbox.

### Where a partial is declared

A partial such as
`type Button = EmailPartial { label: PresentationText  url: Url }` is
declared in `shared/emails/` or a domain's `emails/`, with its `.html`
and `.txt` beside it as an email's are, and called with its fields by
name.

## How every outside call is made safe
<!-- topic: how-outside-calls-are-made-safe (was the-seam-every-outside-call-goes-through) -->

Every call that leaves your app's process, to a capability or to a
provider, goes through one entry point in the runtime, so that it is logged,
faked in tests and never repeated when repeating isn't safe. That entry point
is the seam. This topic is how it carries out
[Capabilities the built-in services use](#capabilities-the-built-in-services-use),
[A send whose outcome is unknown](#a-send-whose-outcome-is-unknown) and
[Outside calls hold no transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction).

### One way out

Both executors call the same entry point. A driver is named by the
connection it serves ([Connecting in `app.jadpo`](11-integrations.md#connecting-in-appjadpo))
and answers in one of five ways:

- a value;
- one of its operation's own failures, which the call maps;
- *surely did nothing*;
- *may have acted*;
- *misconfigured*.

A call to a connection that no driver fills is `misconfigured` and is
never sent.

### Logged without its values

Each call is logged as it goes out, and again when it is answered. The
log has its connection and operation, and whether it may be sent again:
it changes nothing, it changes something under a key, or it changes
something with no key. It also has where its answer came from (the
driver, a fake or a replay), when it went out, how long it took, and how
it ended.

The log never has the call's input or its answer, which can hold secrets
and personal data. `jadpo calls`'s full values in development are kept
apart, by `jadpo dev`'s host only
([Provider calls in development: `jadpo calls`](17-debugging-and-review.md#provider-calls-in-development-jadpo-calls)).
A response carries its request's log.

### Recorded and replayed

A recording keeps each call's answer, in order, beside the random bytes
it keeps. A replay gives the answers back without the calls going out. A
replayed call that isn't the recording's next one is refused before it
goes out.

### `outcome_unknown` only where a repeat could act twice

A call that may have acted raises `outcome_unknown` when it changes
something with no key. One under a key, or one that changes nothing,
raises `unavailable`, since sending it again acts only once.

### A delivery can go to a capability

Besides running a subscriber's action, a delivery can hand its event
whole to an operation of the capability a connection fills, as an
`EmailMessage`'s delivery does. Its record alone says it was sent: there
is no action, so there is no handled record.

### Parked, never sent again blindly

A delivery is parked as `outcome_unknown` for an operator when its send
may have acted and has no key
([What an operator sees](12-jobs-and-events.md#what-an-operator-sees)).
That happens when its driver said so, when its run's time ran out while
the send was out, or when its worker was lost while it was out. An
unkeyed send is marked `sending` on its delivery record before it goes
out, so the sweep parks a delivery whose lease passed instead of
claiming it again.

- **A subscriber's action** that sent such a call and then ended in a
  way that is otherwise retried, such as a store that couldn't be
  reached or its time running out, is parked too, since a retry would
  send the call again. One that fails for good stays `failed`.
- **After a concurrent change**, an action that sent such a call is
  never run again
  ([All-or-nothing actions and concurrent changes](06-reads-and-writes.md#all-or-nothing-actions-and-concurrent-changes)).
  It stops as `outcome_unknown`, which a route keeps for its client's
  key and a delivery parks
  ([Several changing calls in one action](12-jobs-and-events.md#several-changing-calls-in-one-action)).
- **A send under a key**, or one that surely did nothing, is retried as
  any delivery is.
- **A lost worker.** A subscriber's action whose worker is lost while
  its call is out is handled by the step record
  ([Several changing calls in one action](12-jobs-and-events.md#several-changing-calls-in-one-action)).
  One lost with a [Matter command](11-integrations.md#commands-that-are-safe-to-send-again)
  out that steps a value, such as `toggle`, has its delivery parked, as an
  unkeyed send's is: the delivery is marked `sending` before the command
  goes out.
- **An outcome that couldn't be kept.** A Matter command's outcome is
  written to its log. When it can't be, a command that steps a value is
  `outcome_unknown`, whatever the device answered.
- **A schedule's run** has no retry to stop, since its next run is the
  next tick's, so its run record keeps how it ended.

### No call inside an open transaction

What the action has only read is a snapshot, which the call closes. A
call made once the action has written, while its transaction is open, is
refused before it goes out, with a fault naming the call and saying to
make it before the action's first write
([Outside calls hold no transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).
The checker proves the order. Calls made by a batch's items run inside
their batch's transaction, and are refused the same way.

### Fakes wrap the host

A fake is a wrapper around the host that puts a scripted driver in
place of some connections, and leaves everything else as the host's own.
A test runs on it, and `jadpo dev`'s host gives a package's fake the
same way. The runtime's Rust tests share one test host, which fakes wrap
the same way.

## File fields, `put`, `read` and the disk driver
<!-- topic: files-put-read-and-the-disk-driver-in-development -->

A `File` field, `store.put` and `store.read` each refuse what doesn't fit.
This topic has the exact rules, and where `jadpo dev` and tests keep files, for
when a write is refused or a read is too large ([Files](#files) has how to use
them).

### What a `File` holds

A `File` holds the connection its bytes are in, the key the runtime made
for them, its name (none for one `store.put` made), its size, its
`FileType` and the hash of its bytes. It is kept as its JSON in a `jsonb`
column.

Only the runtime builds one: `File { ... }` is `type.not_record`.

Nothing from outside carries a `File`, which would let the sender name any
file. It is `type.batch_input` in an `Input` or a route's placeholder, in an
operation's `output:` or `wire_output:`, in a webhook's event, and in an event
a queue lists.

A route sends a `File` as a [signed link](#downloading), in its `output:` and
in a failure's `client:` alike. A failure's `internal:` fields stay on the
server and may hold one.

A `File` in an operation's `input:` or a webhook's `reply:` is sent as its
bytes, Base64 in the JSON as a `FileContents` is, never its store or key. Each
is read whole from its store as the call is made, or once the reply's action
has committed, and held to `store.read`'s 10 MB: a larger file, or one whose
bytes are gone, is a fault, and nothing is sent
([Types](11-integrations.md#types)). A person's [export](15-personal-data.md#export)
holds each `File` it reaches, however deep, as its signed link.

Each of these holds however deep: a list, a map, an `Object`, an entity's field
named as a type, a `pick:`, or an `ExportSummary`, which holds the file it
wrote. The other ways a value leaves or arrives refuse one too:

| Where | Refused as |
|---|---|
| A prompt's field, however deep | `prompt.placeholder_type` |
| A model's `as:` | `semantic.ai_output_type` |
| `json.write`, `json.read` and `text.parse` | `type.mismatch` |
| `crypto.verify_jwt`'s `as:` | `type.mismatch` |
| A row an export writes | `type.batch_row_invalid` |
| A row an import reads | `type.batch_input` |
| An email's template | `email.template_value_invalid` |
| A message's wording | `translation.field_type` |
| A setting in `config.jadpo` or a package's `settings:` | `configuration.type_unsupported`, `package.provider_invalid` |
| A feature flag | `flag.declaration_invalid` |
| A search's fields | `search.settings_invalid` |

A `File` field on an `EmailMessage`, and a list, set or map of them, is sent
as attachments, the bytes rather than the store and key
([Attachments](#attachments)). An audited entity's history keeps a `File` as
its id, name, size and digest ([Files in a history](#files-in-a-history)).

A program reads none of its parts. `file.key`, and `file.nope`, are
`type.field_on_non_record`, in code and in a template.

### A `File` field's settings

- `store:` must name a connection that provides `files`.
- `max_size:` is required: a whole number of `b`, `kb`, `mb` or `gb`,
  each a thousand times the last. `5mb` is 5,000,000 bytes, which is why
  this page writes "100 MB" apart from "16 MiB".
- `types:` is optional.

A mistake in any of them is `data.file_field_invalid`. The three
settings on a field that isn't a `File` are `type.unknown_setting`.
Every write of the field holds the file it is given to them
([What a write checks](#what-a-write-checks)).

### `store.put(bytes, type)`

You call `store.put` only in an action, before its first write, as every
outside call is made. Its key is made from the invocation's randomness,
so a replay keeps it. It goes out as a keyed call, since writing the
same key again writes the same object, which never changes.

A store with no room answers `storage_full`, the call's one condition.
Its `attempt` maps it to a failure of kind `unavailable`; it isn't a
fault of a value, so `invalid:` doesn't cover it. A store that can't be
reached is the runtime's own `unavailable`.

### What a write checks

A `File` is kept in a field only when it fits the field's settings.
Every `create`, `update` and patch that sets a `File` field checks,
before its statement runs, that the file is:

1. in the store the field's `store:` names;
2. of a type its `types:` lists, when it lists any;
3. no larger than its `max_size:`.

A file that breaks one stops the write with the fault `file_refused`,
naming the field and what didn't fit, and nothing the action wrote is
kept ([Defects](04-failures.md#defects)). It is a fault, not a failure,
because only the runtime makes a `File`, from the bytes, the type and
the store the action gave `put`, so the mismatch is the program's own.
Bound the bytes before the put, such as by the `max_length:` of the
text they are made from, or change the field's settings. Clearing a
field, or a patch that leaves it out, checks nothing.

Here the bakery's sheets are at most 32 bytes, so a four-line sheet
isn't kept:

```jadpo check project=files-held file=app.jadpo hidden
application {
    connections: {
        sheets: {
            driver: Driver.disk
            path: "/var/lib/bakery/sheets"
        }
    }
}
```

```jadpo check project=files-held file=domains/bakery/types/sheet_text.jadpo hidden
/// A price sheet as a supplier sends it.
type SheetText = Text {
    min_length: 1
    max_length: 100000
}
```

```jadpo check project=files-held file=domains/bakery/types/supplier_name.jadpo hidden
/// Who sent a price sheet.
type SupplierName = Text {
    min_length: 1
    max_length: 80
}
```

```jadpo check project=files-held file=domains/bakery/failures/sheet_not_kept.jadpo hidden
/// The sheets store had no room for a sheet.
type SheetNotKept = Failure {
    kind: FailureKind.unavailable
    message: "There was no room to keep the sheet."
}
```

`domains/bakery/entities/price_sheet.jadpo`:

```jadpo check project=files-held file=domains/bakery/entities/price_sheet.jadpo
use bakery/types { SupplierName }

/// A supplier's price sheet, kept as it was sent.
entity PriceSheet {
    id: Uuid
    supplier: SupplierName
    sheet: File {
        store: sheets
        max_size: 32b
        types: [FileType.csv]
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=files-held file=domains/bakery/actions/keep_prices.jadpo hidden migrate=initial
use app { sheets }
use bakery/entities { PriceSheet }
use bakery/types { SheetText, SupplierName }
use bakery/failures { SheetNotKept }

/// Keeps a price sheet as its supplier sent it.
action keep_prices(supplier: SupplierName, sheet_text: SheetText) fails SheetNotKept -> PriceSheet {
    var sheet: File = attempt sheets.put(encoding.to_utf8(sheet_text), FileType.csv) {
        storage_full: SheetNotKept
    }
    return PriceSheet.create {
        set: {
            supplier: supplier
            sheet: sheet
        }
    }
}
```

`domains/bakery/actions/keep_prices.test.jadpo`:

```jadpo check project=files-held file=domains/bakery/actions/keep_prices.test.jadpo expect=test.fault
use bakery/entities { PriceSheet }
use bakery/types { SheetText }

test "a short sheet is kept" {
    var price_sheet: PriceSheet = attempt keep_prices("Millers", "flour,1.20\nrye,2.40\n")
    assert price_sheet.supplier == "Millers"
}

test "a longer sheet isn't kept" {
    var sheet: SheetText = "flour,1.20\nrye,2.40\nspelt,3.10\noats,0.90\n"
    var price_sheet: PriceSheet = attempt keep_prices("Millers", sheet)
    assert price_sheet.supplier == "Millers"
}
```

```text output
FAIL  a longer sheet isn't kept
 --> domains/bakery/actions/keep_prices.test.jadpo:11

  fault: file_refused in action keep_prices
  at: domains/bakery/actions/keep_prices.jadpo:11:12
   |
11 |     return PriceSheet.create {
   |            ^^^^^^^^^^^^^^^^^^^ not kept
  reason: `PriceSheet.sheet` holds files of at most 32 bytes, and this one is 41 bytes; a field keeps only a file that fits its settings, so the write stopped before it ran and nothing the action wrote was kept.
  next: Bound the bytes before they are put, such as by the `max_length:` of the text they are made from, or raise `PriceSheet.sheet`'s `max_size:` (agent)
  stack: domains/bakery/actions/keep_prices.jadpo:11       action keep_prices
         domains/bakery/actions/keep_prices.test.jadpo:11  test "a longer sheet isn't kept"

  what ran: action keep_prices         fault file_refused
              call sheets.put          answered
              write PriceSheet.create  fault file_refused
  clock: 2000-01-01T00:00:00Z
  rule: test.fault
  rerun: jadpo test domains/bakery/actions/keep_prices.test.jadpo:11 --seed 1

test failed: 1 failed, 1 passed, 2 action tests
```

### `store.read(file)`

`store.read` reads at most 10 MB into memory. Reading a field whose
`max_size` is over that is `type.file_read_too_large`, where it is read.
A `File` whose field isn't known, such as a parameter of type `File`, is
held to the limit as it runs, and going over it is a fault. A file whose
bytes are gone from its store is a fault too.

`FileContents` is the file's bytes, and a program reads none of its parts.
It goes to a provider: an operation's `input:` holding one sends its Base64 in
the JSON, as `Bytes` is sent.

Three other places can hold one on its way there:

- **An event's field**, so a subscriber can pass the bytes on. They are kept in
  the outbox, as Base64 in the event's JSON, until the event is deleted
  ([What the tick deletes](12-jobs-and-events.md#what-the-tick-deletes)): 24
  hours after it was emitted once every delivery has succeeded, and for as long
  as a delivery has failed. An event's JSON is at most 64 KB, so `emit` faults on
  a larger file.
- **A failure's `internal:` field**, which stays on the server, so the caller's
  answer holds none of the bytes.
- **An email's field**, which sends the bytes as an attachment, kept in the
  outbox as an event's field is ([Attachments](#attachments)).

Nothing else takes it:

| Where | Refused as |
|---|---|
| An entity's field | `toolchain.not_built_yet` |
| An `Input` or a route's placeholder | `type.batch_input` |
| An operation's `output:` or `wire_output:`, a webhook's event, an event a queue lists | `type.batch_input` |
| A route's `output:` or a failure's `client:` | `toolchain.not_built_yet` |
| A partial, or an email's field holding one other than as itself or in a list, set or map's values ([Attachments](#attachments)) | `toolchain.not_built_yet` |
| A prompt's field | `prompt.placeholder_type` |

Each holds however deep, but for an email, whose objects are read for their
other fields. A provider's own bytes come as
`Bytes`, which `put` keeps.

Like `put`, `read` is called only in an action, before its first read or
write. A test reaches files through the application's actions.

### The disk driver in `jadpo dev`

`jadpo dev` keeps every store of files under
`.jadpo/files/<connection>/`, whatever its driver, so nothing leaves
your machine:

- Each file is kept under its key, sharded into two directory levels by
  its id. A key of any other shape is refused, and so is a symbolic link
  anywhere on the way.
- A file is written to a temporary file readable by the application's
  user only, synced, and renamed into place, and its folder is synced.
- A full disk answers `storage_full`, and so does a put below the
  store's `free_space_floor:`, as it does in production.

Its reads and writes block, a window of at most a megabyte at a time,
on your own disk.

### Files in a test

In a test, one in-memory store serves every connection
([Provider calls and capabilities in tests](13-testing.md#provider-calls-and-capabilities-in-tests)),
and a file helper's run reads two rows a batch. `fixture_file` keeps a
file from the test's domain's `fixtures/files/` in it, and
`fakes: { <store>: unavailable }` or `storage_full` makes it fail every
call, or every write, for the rest of the test ([Files](13-testing.md#files)).

## How an export writes its file
<!-- topic: export-file-pieces (was files-an-export-s-pieces) -->

A large export is written a page of rows at a time, and each page is a
piece of the file. This topic is what that asks of the `files`
capability ([How an export's run is kept](12-jobs-and-events.md#how-an-exports-run-is-kept);
[Data formats](19-standard-library.md#data-formats-json-csv-tsv-and-json-lines)).

### Writing the pieces

Each page's rows are written by an ordinary keyed `put`, under a key
made from the file's own key (`jadpo_std::files::piece_key`). That key
has the runtime's shape, so a driver refuses no piece, and finds each
piece from the file's key alone.

Two more operations go through the seam, each a keyed call:

- `join(key, pieces, type)` joins the pieces, in order, into the file
  under `key`. Repeating it once the file is whole does nothing.
- `discard(key, pieces)` drops a cancelled export's pieces, and its file
  if they were joined.

A store with no room answers `storage_full`, and a join with a piece
missing answers `not_found`.

### The disk driver joins whole

The disk driver copies the pieces in order into a temporary file
readable by the application's user only, a window at a time. It syncs
the file, renames it into place and syncs its folder, then removes the
pieces, so the file appears whole or not at all. The in-memory store a
test's files are in does the same in memory.

### `FileType.json_lines`

`FileType.json_lines` is a written JSON Lines file's type,
`application/jsonl`, as jsonlines.org names it. It comes after `json`.

## Reading gzip
<!-- topic: reading-gzip -->

Some uploads arrive as gzip files, such as a supplier's `.csv.gz`. This
topic is how one is read ([Compressed uploads](#compressed-uploads)).

### Only the file helpers unpack, and only when told how far

A file whose first two bytes are gzip's magic number is unpacked by a
format helper given `max_unpacked_size:`
([Data formats](19-standard-library.md#data-formats-json-csv-tsv-and-json-lines)),
and by nothing else. `store.read` gives its bytes as they are stored, and
a helper given no `max_unpacked_size:` stops the run before its first
row.

The limit is the most text the run reads. The run stops at the row that
would reach past it, with the rows wholly inside it done, and unpacks at
most 64 KiB past it, so a small upload can't unpack to gigabytes.

### gzip as RFC 1952 writes it, every member in turn

A gzip file is one member or more, one after another, as
`cat a.gz b.gz` makes, and Jadpo reads them as one text.

- Each member's header is read whole, with every optional part its
  flags say it has (an extra field, a name, a comment), and its own
  CRC-16 checked when it has one.
- A reserved flag, a method other than deflate, or anything after a
  member that isn't another member is damage.
- Each member's trailer is held to what the member unpacked to: its
  CRC-32, and its size modulo 2³².

A damaged file, and one cut short inside a member, stop the run where
the damage is found, with the rows before it done. No other compression,
and no archive such as zip or tar, is opened.

### Unpacked as it is read, never whole

The packed bytes are read from the store through the seam a window at a
time, as a plain file's are, and unpacked (with miniz_oxide's streaming
inflate) only as far as a page needs. gzip can't be entered part way, so
a runner that picks up a run unpacks the file from its start to the
run's position, discarding what comes before. Within one runner, each
page carries on from the last.

### A file that isn't gzip

A file that isn't gzip is read as it is, whatever `max_unpacked_size:`
says, so one helper serves uploads that are packed and ones that
aren't.

## Flag rules: declaring, reading, testing
<!-- topic: flags-declared-read-and-tested -->

This topic has the exact rules for declaring a flag, reading it and covering it
in tests, for when `jadpo check` refuses one
([Feature flags](#feature-flags) has how to use them).

Each flag in `flags { }` is a `Bool` or an enum whose variants carry no
data, with a `default:` written as a test's `flags:` writes a value, an
`owner:` in quotes, and an `expires:` date in quotes, `"2027-01-31"`. A
flag missing one of the three, giving one that isn't valid, of another
type, or declared twice is `flag.declaration_invalid`. `client: true`
or `false` says whether `GET /flags` answers it
([`GET /flags`](#get-flags)). `by: FlagKey.user`, the default, or
`by: FlagKey.tenant` says what its rules are decided by; any other `by:`,
and `FlagKey.tenant` in an app whose root policy names no `tenant:`, is
`flag.declaration_invalid`.

### Where it is read

An action, a test and a route's `run:` arguments read `flags.<name>`; a
test's read gives what its `flags:` says. A function, a constant, a rule
or a template reading one is `flag.read_context`, and a name no flag has
is `flag.unknown`, in code and in a test's `flags:`, with the nearest
flag's name offered.

A flag decided by tenant is read as `flags.<name>(<id>)`, one argument,
given in order, of the type of the tenant's `id`, `Company.id`; an
argument of another type, or more than one, is refused as any call's is.
Reading it as `flags.<name>`, or with no argument, and giving an
argument to a flag decided by user, are `flag.tenant_read`, as is a
route's `run:` passing one, since a `run:` argument names no tenant.

### The state each server holds

`jadpo_flags` holds a row for each flag that has been changed: everyone's
value, `NULL` for the `default:`; the named users' values, an object of
each user's `id` to a value; the named tenants' values, `tenants`, an
object of each tenant's `id` to a value, on a flag decided by tenant;
and the shares, of users or on a flag decided by tenant of tenants, an
array of `[value, percent]` pairs in order, each a whole percentage. A
value is `true` or `false`, or a variant's name. A flag with no row, and
a value no variant has any more, give the `default:`.

Each server reads the table at most every five seconds, as a request or
a tick begins, so a change applies within ten seconds. A read that
fails keeps what the server had, or nothing, which gives every flag its
`default:`, and the next is tried five seconds later. The first flag an
operation reads fixes the state for the rest of it, and each flag's
value is worked out once per operation, and a flag decided by tenant
once for each tenant read.

### Who is in a share

A user's place among 100 is the first eight bytes of the BLAKE3 hash of
the flag's name, a zero byte and the user's `id` in lowercase, read as a
little-endian number, modulo 100. A user whose place is below the first
share's percentage gets its value, below the first two shares' sum the
second's, and so on; anyone else gets everyone's value. A named user's
value comes before any share. A service, a schedule's run, a
subscriber's delivery and a request no one signed in to have no user, so
they get everyone's value.

A flag decided by tenant places the tenant the read names the same way,
by the tenant's `id`, after its named tenants; whoever is calling, the
caller or none, makes no difference.

### Judging a flag's date

`jadpo check` judges `expires:` at today and `jadpo build` at the
commit's date, both in UTC, or at `SOURCE_DATE_EPOCH` when it is set. A
flag is past its date from the day after it, and `flag.expired` names
its owner. Running a program or its tests judges no date.

## Flag rules: changing, listing, removing
<!-- topic: flags-changed-listed-and-removed -->

This topic has the exact rules for changing a flag while your app runs, what
each change logs, and how `remove` rewrites your source
([Feature flags](#feature-flags) has how to use them).

`jadpo flags` reads and changes `jadpo_flags` in the flags' store, found
as `jadpo schedules` finds its database, and runs none of the app's code
([`jadpo flags`](14-tooling.md#jadpo-flags)).

### Setting a value

`jadpo flags set <flag> [<value>]` changes one part of the flag's state
and leaves the rest:

- With no option, `<value>` becomes everyone's value.
- `--users <id>,<id>` gives those users `<value>`, each `id` a `Uuid`.
- `--tenants <id>,<id>` gives those tenants `<value>`, on a flag decided
  by tenant. `--tenants` on a flag decided by user, and `--users` on one
  decided by tenant, are `cli.flags_arguments`.
- `--percent <n>` replaces the shares with one, `<value>` for `n`% of
  users, or of tenants on a flag decided by tenant; `--percent 0`
  removes them.
- `--split <value>=<n>,…` replaces the shares with one for each value,
  in the order written, the percentages adding up to 100 or less. It
  takes no `<value>`, and not with `--percent`.

`--users`, or `--tenants`, and `--percent` go together. A `Bool` flag's `<value>` is
`true` when an option is given without one. A value is written as a
test's `flags:` writes it, `true` or a variant's name.

`jadpo flags reset <flag>` gives everyone the `default:` again, its row
deleted; with `--users` or `--tenants`, only those users or tenants stop
being named.

### The log

Each change writes a row of `jadpo_flag_changes` in the same statement
as the change, or on D1 in the same batch: when, the flag, `set` or
`reset`, its state before and after (`value`, `users`, `shares`, and
`tenants` when it names any), the name the operator's machine gives
(`USER`, else `LOGNAME` or `USERNAME`), and the database role PostgreSQL
authenticated (`session_user`), which the statement reads itself so it
can't be faked. D1 has no roles, so a D1 store's row holds `d1`. The screen shows both, as `jadpo deliveries` does. A row is kept
for good: changes are few, and a flag's history is what a reviewer reads
when a release went wrong. Its rows, like `jadpo_flags`, hold named
users' `id`s; a person's erasure takes their `id` out of both
([Erasures](15-personal-data.md#erasures)). A change it touches stays,
without them, and a flag that named only them has no named users left.
In the store that holds their own record this is part of the statement
that erases them; when the flags are in another store it follows after
the commit, as records there do ([Records in another
store](15-personal-data.md#records-in-another-store)), and the replay at
every start reaches both, so a restored backup is erased too. It moves
the row's `set_at` on. A change is made only to the row as it was read,
so of two operators acting at once, one acts and the other is told it
changed (`flags.unavailable`), and an operator who read a row before an
erasure can't write the person back.

There is no production guard and no prompt. Changing a flag is the point
of a running app's flags; a change is logged, reversible and reaches
every server within ten seconds.

### Ready to remove

A flag is ready to remove when every caller gets one value (each named
user's or tenant's, each share's with a percentage above 0 and everyone's
are the same) and its row last changed seven days ago or more. A flag never
changed has no row, so it is never marked: it hasn't been released.

### Both values tested

`flag.value_untested` follows the calls each test makes, through the
actions and fixtures it reaches and the routes it sends requests
through (their `run:` and the action it runs), to every `flags.<name>`
in the bodies it reaches, whichever branch of them it takes. A test gives each flag its `flags:` value, or the
`default:`. A read the reaching tests don't give every value is an
error at the read, naming the values missing, and it can't be declined.
A test's own read of a flag isn't counted.

### Removing

`jadpo flags remove <flag> --keep <value>` refuses a project that
doesn't check, and refuses `<value>` that isn't one of the flag's. Then:

- A read that is an `if`'s whole condition, alone, behind `!`, or
  compared with `==` or `!=` to a value, decides the `if`: its block or
  its `else` stays, unwrapped to the enclosing block, and an `else if`
  chain keeps its own conditions. When the kept block ends by
  returning, what came after it in the same block can't run and goes.
- Every other read becomes the kept value, `true` or `Type.variant`.
- The declaration goes from `flags { }`. When it was the last, `flags {
  }` stays, empty, so `jadpo_flags` and its log stay, an erasure still
  reaches them, and nothing is due. `jadpo migrate new <purpose> --drop
  jadpo_flags` drops both in a migration of its own, with a person's
  acceptance ([Removing data](05-data.md#removing-data)).
- Each test's `flags:` line for it goes, and `flags:` with it when it
  was the last. A test whose value was another and that reached a read
  goes whole; here a read inside an `if` another flag decides is
  reached only by the tests whose values take that branch.

- An enum flag's type goes too when nothing uses it any more, and its
  file when nothing else is in it.

Imports a change leaves unused go, and each file is formatted as it
was. The result is checked, and undone with its errors when it doesn't
check. A flag a route's `run:` passes on is refused before anything
changes, since a route's `run:` passes no value written out: the
action reads the flag itself first.

### `GET /flags`

Each API with a record gets `GET <prefix>/flags` while a flag has
`client: true`. It is authenticated as the API's routes are, and
answers with a JSON object of each `client: true` flag by name, a
`Bool` as `true` or `false` and an enum as its variant's name, worked
out for the caller as an action's read is, with `cache-control:
no-store`. The OpenAPI document gives its schema, the enum's values
listed. A route the app writes at that path is `route.path_overlap`.

A flag decided by tenant is answered only for `?tenant=<id>`, the one
query `GET /flags` takes while it answers such a flag, worked out for
that tenant, and only to a signed-in user holding a membership in it,
in any role that counts for how they signed in. For anyone else it is
left out of an answer that is otherwise the same, with the same status,
whether the tenant exists or not, and a store that can't be read leaves
it out too. A `tenant` that isn't a `Uuid` is `invalid_input`, as for
any route. The OpenAPI document lists `tenant` as an optional query
parameter, and such a flag as an optional property; the API's record
lists `query tenant: Uuid` and the flag `by tenant`.

## What Jadpo generates from thresholds
<!-- topic: monitoring-thresholds-generated -->

`jadpo check` reads each domain's thresholds and writes rules a monitoring tool
can load. This topic has the exact rules and what it writes, for when a
threshold is refused or you connect the rules to a tool
([Monitoring](#monitoring) has how to write one).

### Where they are read

A domain has one `thresholds { }`, in its `monitoring.jadpo`; a second,
or one in any other file of a project, is
`threshold.declaration_invalid`. A loose file may hold one, watching
what the loose files declare. A threshold's name is unique in its
domain, and its subject, as an acceptance names it, is
`<domain>.<threshold>`.

### In the deployable

The per-request limits, `duration:` and `queries:`, go into the
runtime's plan with the identity key of what each watches, so both
executors and every deployable hold the same thresholds. They are what
the `telemetry:` section judges each request by: one that goes past
either has its whole trace sent (`Trace.slow`). Every duration a
threshold names, per request or across them, is also kept, as a bucket
of its subject's duration histogram.

### The rules in `build/monitoring/`

`jadpo check` writes two files once the thresholds read cleanly, and
none while there are no across-request limits or floors:

- **`prometheus.yaml`**, Prometheus alerting rules: a group for each
  domain, `jadpo.<domain>`, and `jadpo.files` for the disk floors, with
  an alert for each across-request limit, named
  `<domain>_<threshold>_<limit>` and labelled `jadpo_threshold` with its
  subject, its `///` line as the summary.
- **`openslo.yaml`**, OpenSLO v1: a `Service` for each domain and an
  `SLO` for each percentile and `server_failures:`, each counted by
  `Occurrences` over a rolling `within:`. A `p95: 300ms` is the share of
  requests done within 300 ms, with a target of `0.95`; a
  `server_failures: 1%` the share that didn't fail on the server, with a
  target of `0.99`. `oldest_waiting:` and the floors are conditions
  rather than objectives, so they are Prometheus rules only.

The rules read the metrics the runtime will send, under the names a
Prometheus that takes OpenTelemetry gives them:

| Metric | Prometheus name | Attributes |
|---|---|---|
| A route's duration, a histogram in seconds | `http_server_request_duration_seconds` | `http.request.method`, `http.route` as `jadpo routes` prints it, `http.response.status_code`, `jadpo.path` and `jadpo.path_key` |
| An action's, query's, schedule run's or delivery's duration, a histogram in seconds | `jadpo_run_duration_seconds` | `jadpo.kind` (`action`, `query`, `schedule`, `subscriber`), `jadpo.name` (`hello.greet`), `jadpo.outcome` (`ok`, `failure`, `server_failure`) |
| The age of a subscriber's oldest waiting delivery, a gauge in seconds | `jadpo_delivery_oldest_waiting_seconds` | `jadpo.name` |
| The share of a disk store's disk that is free, a gauge from 0 to 1 | `jadpo_files_free_ratio` | `jadpo.connection` |

Each duration histogram has a bucket boundary at every duration a
threshold on it names, so a percentile's count is exact rather than
read between buckets.

### In the manifest

Each threshold is a `threshold` node named by its subject, with a
`uses` edge to what it watches, `watches` saying what kind of thing that
is, and its limits as written, its per-request ones under `perRequest`
and the others under `acrossRequests` beside `within`. A disk store's
floor is a `threshold` node named `<connection>.free_space_floor`, which
watches `disk` and uses its connection.

## What is built
<!-- topic: built-in-services-built -->

The errors this page describes are built with the feature they belong to.

| Feature | Status |
|---|---|
| Email | Built: email's templates, the shared layout, `email:`, sending after commit through the SMTP driver, attachments and parking ([Email rules: templates and sending](#email-rules-templates-and-sending)). The SMTP conversation runs in the driver, over the host's transport and its TLS upgrade. Bulk mail through a connection of its own, with its one-click unsubscribe, honoured as each is sent ([Bulk mail](#bulk-mail)). |
| Jadpo's own magic-link email | Built: at all five levels, worded by Jadpo or reworded by the app, wrapped in the app's layout, the app's own email filled with the link and the code, or the app's own sending given them ([Jadpo's own magic-link email](#jadpos-own-magic-link-email), [Your own magic-link email](#your-own-magic-link-email)). |
| The privacy emails | Built: the address check, export ready, erasure confirmed and erasure completed, each at the five levels ([Every built-in email](#every-built-in-email)), interpreted and compiled. |
| Mail packages | Built: a mail package as the connection, partials and `email.sent` ([Mail packages, partials and `email.sent`](#mail-packages-partials-and-emailsent)). |
| The dev inbox and the health score | Partly built: the dev inbox, `jadpo email`, the health score, `email.health_problem` and `jadpo email check-domain`, with a mail package's own records ([The dev inbox and the health score](#the-dev-inbox-and-the-health-score)), with SpamAssassin's rules in the score ([SpamAssassin in the health score](#spamassassin-in-the-health-score)). Not built yet: the inbox page as part of the developer console, with a trace page of its own to link each mail to; until then each mail names its `jadpo trace` command. |
| Rate limits | Partly built: default rate limits with routes, a route's and an API's own `rate_limit:`, and their store: a Redis connection, natively and on Workers ([The Redis driver](#the-redis-driver)), or on Workers Cloudflare's rate-limiting binding ([Rate limits on Workers](#rate-limits-on-workers)); and turning a limit off, `rate_limit: none` on a route or an API with its acceptance, `PolicyChange.rate_limit_removed`, natively and on Workers ([Turning a limit off](#turning-a-limit-off-rate_limit-none)). The binding's windows, the Wrangler entries and what its documentation says of locations and accuracy aren't yet checked against the real edge. |
| Caches | Built: a query's `cache:` and an entity's record cache in a Redis connection, natively and on Workers, or in `Driver.memory` natively, with `connection.memory_cache` ([Cache drivers and what a cache may hold](#cache-drivers-and-what-a-cache-may-hold), [How a cache is kept](#how-a-cache-is-kept)). |
| Outside calls | Built: the one place in the runtime every capability's calls go through, with a delivery that hands its event to a capability, parked as `outcome_unknown` when a send without a key may have acted ([How every outside call is made safe](#how-every-outside-call-is-made-safe)). |
| Files | Partly built. Built: the `files` capability's first part, its calls made the same way: `Driver.disk` and [`Driver.s3`](#the-s3-driver) connections, `File` fields, `store.put`, `store.read` with its whole-read cap and its two errors, the disk driver `jadpo dev` keeps files with and the in-memory store a test's are in, which the file helpers' reads walk ([Data formats](19-standard-library.md#data-formats-json-csv-tsv-and-json-lines); [File fields, `put`, `read` and the disk driver](#file-fields-put-read-and-the-disk-driver)); every write of a `File` field holding the file to the field's `store:`, `types:` and `max_size:` ([What a write checks](#what-a-write-checks)); the pieces the file helpers' writes put, joined into one file or dropped by the store ([How an export writes its file](#how-an-export-writes-its-file)); and a gzip file unpacked as the file helpers read it, up to `max_unpacked_size:` ([Reading gzip](#reading-gzip)). A native deployable's disk driver keeps each store at its `path:`, made the app's user's alone as it starts, a root other users can write to not built, and a write below `free_space_floor:` answering `storage_full`, in `jadpo dev` too; `jadpo check` refuses a `path:` that is relative or inside the project ([`connection.disk_path_invalid`](../errors/connection.disk_path_invalid.md)); and the manifest lists the disk stores that keep a deployable on one server ([The disk driver](#the-disk-driver)). A file's bytes are deleted once no record holds it, after the change commits, through the generated subscriber `files <store>`, and a day after a `put` when no record ever held them, a person's erasure and retention included, a `File` inside a structured field held as a `File` field's is ([Deleting and erasing](#deleting-and-erasing)). The floor is a monitoring threshold ([Monitoring](#monitoring)). A `File` an `Output` or a person's export reaches goes out as a signed link valid for five minutes, served from the disk with single ranges, `If-Range` and an ETag from the file's hash ([Downloading](#downloading)). A client's file reaches a store through a [slot](#uploading), single or [in parts](#large-uploads-go-in-parts): `Entity.field_upload()`, the disk driver's upload address, and a `FileUpload` attached by an ordinary create or update. A test keeps a fixture file in its in-memory store with `fixture_file`, and tells the store to fail every call or every write ([Files](13-testing.md#files)). `jadpo files` lists a store's files on either driver, or `jadpo dev`'s copy, shows, gets and puts one, and copies every file and the erasure log from one store into another, a disk store's folder among them ([`jadpo files`](14-tooling.md#jadpo-files)). A `File` an operation's `input:` or a webhook's `reply:` holds is sent as its bytes ([What a `File` holds](#what-a-file-holds)), and fields in entities of two databases may name one store of files, each counting its own records' holders ([Deleting and erasing](#deleting-and-erasing)). Not built yet: image variants and scanning when an app needs them, the application's `scanning:` being `toolchain.not_built_yet` where it is written. |
| Flags | Built: `flags { }` of `Bool` and enum flags with their `default:`, `owner:` and `expires:`; `flags.<name>` in actions, tests and a route's `run:` arguments, worked out for the caller from `jadpo_flags` in `flags: { store: }`, held in each server's memory and fixed for the operation; a test's `flags:`; `flag.unknown`, `flag.read_context` and `flag.expired` ([Flag rules: declaring, reading, testing](#flag-rules-declaring-reading-testing)). `jadpo flags list`, `set`, `reset` and `remove`, each change logged in `jadpo_flag_changes`; `flag.value_untested`; and `client: true` with each API's `GET /flags` ([Flag rules: changing, listing, removing](#flag-rules-changing-listing-removing)). A person's erasure takes their `id` out of `jadpo_flags` and `jadpo_flag_changes`, and `jadpo migrate new --drop jadpo_flags` drops both once the last flag has gone ([The log](#the-log), [Removing](#removing)). Flags decided by tenant, `by: FlagKey.tenant`: each read naming the tenant (`flag.tenant_read`), named tenants and a share of tenants, `jadpo flags set --tenants`, and `GET /flags?tenant=` for a member ([A flag for each tenant](#a-flag-for-each-tenant)). |
| Audit | Built, interpreted and compiled: an entity's `audit:`, an entry in the same transaction as each change, a change a delete's cascade makes included, linked to the delete by `cause_entity` and `cause_id` ([Changes a delete's cascade makes](#changes-a-deletes-cascade-makes)); `history` with the record's `read` grant and the fields the caller can read; retention by the purge schedule, and a field's own retention blanking the history's copies of it ([A field with its own retention](#a-field-with-its-own-retention)); a `File` kept as its id, name, size and digest ([Files in a history](#files-in-a-history)); a marked field as a keyed hash, and a sealed field and a `PasswordHash` as changed with no value ([Personal data in a history](#personal-data-in-a-history)); a person's records deleted in code ([Deleting a person's records](#deleting-a-persons-records)); entries deleted with their record by erasure, and `<erased>` in place of the person's values in the history of each record it keeps ([Erasure and the records it keeps](#erasure-and-the-records-it-keeps)); `AuditEntryRecorded` to subscribers and through `publishing` ([Sending audit entries elsewhere](#sending-audit-entries-elsewhere)); and the permissions report's line ([Audit trail](#audit-trail)). |
| Search | Built: on PostgreSQL, `search: { fields: language: }` with its generated column, GIN index and migrations, `matches` with a `SearchText`, the best matches first in keyset pages, and policy over every search ([Search](#search)); in an engine, `store:` naming a connection whose package provides `search`, only equality filters reaching it, its ranked ids read back through the query under policy, a page at a time, every committed change and every erasure reaching it through the outbox, and PostgreSQL's search in its place in `jadpo dev` and tests ([An engine instead of PostgreSQL](#an-engine-instead-of-postgresql)), interpreted and compiled; and `jadpo search reindex`, rebuilding an entity's index from its records. |
| Documents | Built: `type X = Document` in a domain's `documents/` with its `.html` template under the email template rules, the layout in `shared/documents/layout.html` or the one `documents: { layout: }` names, and `documents.html(document, locale:)`, rendering the same HTML interpreted and compiled ([Documents](#documents)); `documents.pdf(document, locale:)` through the connection `documents: { connection: }` names, a package mapping the `documents` capability onto an operation that changes nothing, `timed_out` for its `attempt` to map, a render a route reaches refused (`documents.pdf_in_route`), the provider's `max_concurrent:` held to, the placeholder PDF in tests and `jadpo dev`, and `jadpo package conform <package> documents`, interpreted and compiled ([PDFs](#pdfs)). A provider whose answer is the PDF itself, read whole, as Gotenberg's package, run as a service by `jadpo dev`, answers. |
| Bot protection | Built: the `bot_check` capability through a package's `provides/bot_check.jadpo`, its score against the connection's threshold included; `application { bot_check: }`, a route's `bot_check: true`, and Jadpo's own magic-link and data requests, checked from `X-Bot-Check` before anything runs, within the deadline; `bot_check_failed`; failing closed, or letting requests through with `pass_when_unreachable: true` and its acceptance, listed in the approval report; the local driver in `jadpo dev` and tests, with `fakes: { bot_check: }`, interpreted and compiled ([Bot protection](#bot-protection)). Jadpo's packages for Cloudflare Turnstile (`Turnstile.v0`), hCaptcha (`Hcaptcha.v1`) and Google reCAPTCHA (`Recaptcha.v1`), each sending its secret in the request body through `CredentialScheme.form_field` and passing `bot_check`'s conformance suite ([Jadpo's bot-check packages](#jadpos-bot-check-packages)). |
| The bot-check packages on the registry | Not built yet: `@jadpo/turnstile`, `@jadpo/hcaptcha` and `@jadpo/recaptcha`; the three packages are held with Jadpo's tests, which run them against a server of their own, until each has a repository of its own under jadpo-dev, as Jadpo's other packages have. |
| Outgoing webhooks | Built: chosen events posted to one address, a `Driver.webhook` connection, and to the addresses customers register through the operations generated on each entity whose `webhooks:` lists them, the records of any number of entities each receiving only their own events, each address with its own secret, sealed, signed as Standard Webhooks signs and retried, through the one runtime-owned network exception ([Outgoing webhooks](#outgoing-webhooks)). |
| The `telemetry:` section | Partly built: `telemetry:` with `endpoint:`, `credential:`, `send:` and `detail:`, or the standard OpenTelemetry variables, sending each request's trace, metrics and log events over OTLP as JSON, interpreted and compiled natively, and from a Workers deployable in each request's `waitUntil`, and from a Worker's cron, which tests run under workerd; schedule runs and deliveries as spans of their own, with their durations, failures and lateness, the tick's metrics of skipped ticks, the queue of deliveries waiting and unfinished records, and the alerts' log events, natively and from a Worker; custom metrics in `monitoring.jadpo` and `telemetry.note`, a personal field refused as either; `jadpo dev`'s copy on the machine, `--export-telemetry`, and `jadpo traces`, `jadpo metrics` and `jadpo logs` ([Telemetry](#telemetry)); the manifest protocol, `jadpo manifest send` giving a monitoring product each deployable's manifest and `jadpo manifest protocol` its conformance test ([The manifest protocol](#the-manifest-protocol)). Trace context and request IDs from outside: each request's own trace, continuing the `traceparent` of a service `trusted_apps:` lists once it signs in and linking anyone else's, the seven schemes' IDs as `jadpo.external_id.<source>`, and a provider's request ID from its package's `request_id_header:` on each call's span and a signed webhook's request, every header bounded and refused when malformed, the same in both executors through the one HTTP component ([Trace context and request IDs from outside](#trace-context-and-request-ids-from-outside)). A `traceparent` on each call and each published event through a connection `trusted_apps:` names, naming the call's or the delivery's span, so one Jadpo app's request continues as one trace through another that trusts it, and none to any other provider, publishing destination or customer's address; `trusted_callers:`, the list's old name, refused with the edit to the new one ([Jadpo's own calls to the apps it trusts](#jadpos-own-calls-to-the-apps-it-trusts)). Not built yet: telemetry in the developer console. |
| Path IDs | Built: each request a route or a webhook answers carries its `path` and `path_key`, on its root span, its duration's metric, its failure's and fault's events and `jadpo dev`'s timeline, from either executor, which the gate compares for every route test; the manifest protocol carries the control flow they decode against; `jadpo path` draws one ([Path IDs](#path-ids)); path coverage and production path counts in `jadpo test`, and production counts and query cost in the approval report ([What the graph and production evidence add](17-debugging-and-review.md#what-the-graph-and-production-evidence-add)). |
| Monitoring thresholds | Partly built: `thresholds { }` in each domain's `monitoring.jadpo`, each threshold checked to watch a route, action, query, schedule or subscriber of its domain with limits that apply to it; the per-request limits in the runtime's plan, the across-request limits and the disk floors written to `build/monitoring/` as Prometheus and OpenSLO rules and carried in the manifest; and a limit raised or removed, or a floor lowered, refused by `check` until a `ThresholdChange` acceptance names it ([What Jadpo generates from thresholds](#what-jadpo-generates-from-thresholds)). A route's, action's, schedule's or subscriber's most queries per request, where its `queries:` starts, in the query report. The per-request limits decide which traces `telemetry:` sends whole (`Trace.slow`), and every duration a threshold names is a bucket of its subject's duration histogram ([Telemetry](#telemetry)). Not built yet: starting values from production, and an agent's proposals through the command line's JSON. |

## Errors

- [`connection.disk_path_invalid`](../errors/connection.disk_path_invalid.md)
- [`data.file_field_invalid`](../errors/data.file_field_invalid.md)
- [`type.file_read_too_large`](../errors/type.file_read_too_large.md)
- [`email.template_missing`](../errors/email.template_missing.md)
- [`email.template_value_invalid`](../errors/email.template_value_invalid.md)
- [`email.template_not_allowed`](../errors/email.template_not_allowed.md)
- [`email.partial_invalid`](../errors/email.partial_invalid.md)
- [`email.field_unused`](../errors/email.field_unused.md)
- [`email.health_problem`](../errors/email.health_problem.md)
- [`email.settings_invalid`](../errors/email.settings_invalid.md)
- [`email.attachment_limit`](../errors/email.attachment_limit.md)
- [`email.connection_required`](../errors/email.connection_required.md)
- [`email.sent_context`](../errors/email.sent_context.md)
- [`documents.pdf_in_route`](../errors/documents.pdf_in_route.md)
- [`documents.settings_invalid`](../errors/documents.settings_invalid.md)
- [`search.settings_invalid`](../errors/search.settings_invalid.md)
- [`search.undeclared`](../errors/search.undeclared.md)
- [`bot_check.settings_invalid`](../errors/bot_check.settings_invalid.md)
- [`connection.memory_cache`](../errors/connection.memory_cache.md)
- [`rate_limits.store_invalid`](../errors/rate_limits.store_invalid.md)
- [`rate_limits.store_required`](../errors/rate_limits.store_required.md)
- [`rate_limits.window_unsupported`](../errors/rate_limits.window_unsupported.md)
- [`route.rate_limit_invalid`](../errors/route.rate_limit_invalid.md)
- [`flag.declaration_invalid`](../errors/flag.declaration_invalid.md)
- [`flag.expired`](../errors/flag.expired.md)
- [`flag.read_context`](../errors/flag.read_context.md)
- [`flag.store_invalid`](../errors/flag.store_invalid.md)
- [`flag.store_required`](../errors/flag.store_required.md)
- [`flag.unknown`](../errors/flag.unknown.md)
- [`flag.value_untested`](../errors/flag.value_untested.md)
- [`telemetry.metric_invalid`](../errors/telemetry.metric_invalid.md)
- [`telemetry.personal_data`](../errors/telemetry.personal_data.md)
- [`telemetry.record_invalid`](../errors/telemetry.record_invalid.md)
- [`telemetry.settings_invalid`](../errors/telemetry.settings_invalid.md)
- [`threshold.declaration_invalid`](../errors/threshold.declaration_invalid.md)
- [`threshold.subject_unknown`](../errors/threshold.subject_unknown.md)
