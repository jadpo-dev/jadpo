---
title: Built-in services
area: 16
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Built-in services
<!-- topic: built-in-services -->

Jadpo comes with the features most backends need: file storage, email, search, rate limits,
feature flags, an audit trail and more. You don't install a library or write your own.

Each is part of Jadpo's runtime and runs inside your app's process, never as a
separate container. Some reach an outside service, such as a mail provider,
through a connection you declare in `app.jadpo` ([How packages, connections,
capabilities and services fit
together](11-integrations.md#how-packages-connections-capabilities-and-services-fit-together)).

A feature is built in only when the compiler gains something by knowing about it: a mistake
becomes a compile error, a test or a report is generated, policy or erasure reaches it, or the
runtime does the work with nothing for you to write.
[What isn't built in](#what-isnt-built-in) says why each service is here, and where you set it
up.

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

[Ship a change behind a flag](../guides/13-ship-a-change-behind-a-flag.md) does
the whole job, start to finish.

A feature flag lets you ship code switched off, then turn it on for some
users, a share of users, or everyone, without a deploy.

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

| Line | What it does |
|---|---|
| `/// The one-page checkout…` | Describes the flag. Every declaration needs a description. |
| `new_checkout: Bool {` | Names the flag. It is `true` or `false`. |
| `default: false` | Its value until somebody changes it. |
| `owner: "payments"` | Who answers for the flag. |
| `expires: "2099-01-31"` | The day it should be gone by. |

A flag is temporary: you roll the change out, then remove the flag once everyone has one value.
`jadpo check` fails once a flag is past its date, so none stays by accident. The dates here are far
ahead only so these examples never expire. In your app, pick one a few weeks or months off.

`app.jadpo` needs nothing for it: a project's one database holds the flags.

An action reads it as `flags.new_checkout`. Its result needs a named type, so the app declares one.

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

`if (flags.new_checkout)` reads the flag for whoever is calling. The customers it is on for get one
page, and everyone else gets three.

Code reads a flag in actions and in a route's `run:` arguments. Functions and
queries can't read one (`flag.read_context`), so you pass them its value as a
parameter. As with `clock.now`, the value is fixed for the whole operation, so
one request never sees a flag change halfway through.

Every read needs a test for each value.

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

The first test sets nothing, so the flag has its `default:`. The second turns it on with
`flags: { new_checkout: true }`.

### A flag with named values

```jadpo check project=feature-flags-enum file=app.jadpo hidden
application {}
```

A flag can also be an enum whose variants carry no data. Use one to compare two layouts, or to
choose among more than two.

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

`default: CheckoutLayout.classic` names a variant, where a `Bool` flag gives `true` or `false`.
Reading the flag gives a `CheckoutLayout`:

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

You change a flag while the app runs, with [`jadpo flags`](14-tooling.md#jadpo-flags):

```text
jadpo flags set new_checkout --users 0192f1c4-7a3e-7c1d-9b2a-5e6f7a8b9c0d --percent 10
jadpo flags set checkout_layout --split classic=50,single_column=50
jadpo flags list
```

- The first line turns `new_checkout` on for one named user and for 10% of the rest.
- The second gives half the users each layout.
- The third lists every flag with its state.

**When it applies.** Within ten seconds. Each server holds the flag values in its own memory and
refreshes them at most every five seconds, so reading a flag runs no query. If the database can't be
read, each server keeps the last values it had, or the defaults, so reading a flag never fails a
request.

**Where the state is kept.** In your app's PostgreSQL database, in a table
Jadpo owns, `jadpo_flags`. With several databases, name one with `application {
flags: { store: } }`; with none named, the flags are `flag.store_required`.
Flags are never held in the cache, aren't a capability, and no outside flag
service fills them.

**Which database the command changes.** The one `--url` names, else the address its connection's
setting gives, else a running `jadpo dev`'s. There is no `--env` flag: to change production's flags,
give production's address.

**Who may change one.** Whoever may write to the database, as for every
operator command: Jadpo has no operator accounts of its own. Each change is
logged with who made it: the name the operator's machine gives and the database
role that made it.

### Who gets which value

The first rule that matches wins:

1. Named users get a fixed value.
2. Named tenants get a fixed value, on a flag decided by tenant in place
   of rules 1 and 3 ([A flag for each tenant](#a-flag-for-each-tenant)).
3. A percentage of users. The choice is a stable hash of the flag's name and
   the user's `id`, so the same user always gets the same answer, raising 10%
   to 20% keeps the first 10% in, and each flag picks a different 10%.
4. Everyone else gets the flag's current value, at first its `default`.

The runtime knows the caller, as it does for policy, so you don't pass
it. Schedules and subscribers have no caller
([Policy and background work](09-policy.md#policy-and-background-work)), so they get the
everyone value. An action that needs a user's value later puts it in the event it emits.

A flag with `experiment:` gives its shares to visitors in place of rule 3, signed in
or not ([Trying versions on visitors](#trying-versions-on-visitors)).

### A flag for each tenant

In an app shared by customer companies, you often turn a change on for a whole
company, so that everyone in it sees the same thing. Such a flag says it is
decided by tenant, and each read names the company it is for, since a request
carries no company of its own ([Tenancy](09-policy.md#tenancy)).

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

`by: FlagKey.tenant` makes the flag's value depend on the company. `client:
true` lets the app's pages read it too ([Flags in browsers and
apps](#flags-in-browsers-and-apps)).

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

`flags.new_invoices(invoice.company_id)` asks for that company's value.

Background work reads it the same way. This subscriber prints each invoice as it is raised, with no
caller, and still gets the company's value. `domains/billing/subscribers/print_raised.jadpo`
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

- **Declaring it.** `FlagKey.tenant` needs a `tenant:` in root policy. `by: FlagKey.user` is the
  default.
- **Reading it.** `flags.new_invoices(<tenant id>)` takes a value of the
  tenancy reference's type, `Company.id`. Leaving it out, or naming a tenant on
  a flag decided by user, is
  [`flag.tenant_read`](../errors/flag.tenant_read.md). A route's `run:` can't
  pass one, since a `run:` argument names no company: the action it runs reads
  it.
- **Who gets which value.** Named tenants first, then a percentage of tenants,
  by a stable hash of the flag's name and the tenant's `id`, then everyone.
  There are no named users, so everyone in a company always gets the same
  value.
- **Changing it.** `jadpo flags set new_invoices --tenants <id> --percent 10`
  names companies by `id` and rolls out to a share of them. `--tenants` on a
  flag decided by user is refused, and so is `--users` on one decided by
  tenant, since nothing would read it.
- **In browsers and apps.** `GET /flags?tenant=<id>` answers a tenant's flags
  for a caller who belongs to that company. Without `?tenant=`, for a company
  the caller has no membership in, and for one that doesn't exist, it leaves
  them out, so a caller learns nothing of a company that isn't theirs.

### What the compiler checks

- **A flag's name.** `flags.new_chekout` is `flag.unknown`, like any unknown name.
- **A test for each value.** `jadpo check` fails until the tests that reach
  each read cover both `true` and `false`, or every variant. A test chooses the
  value with `flags: { new_checkout: true }`, beside `clock:` and `config:`
  ([Test settings](13-testing.md#test-settings)), for every caller in the test.
  A flag it doesn't name has its `default:`.
- **Its date.** A flag past its `expires:` date is `flag.expired`, an error
  naming its owner, and you can't decline it. To keep a flag longer you edit
  the date, so keeping one is a reviewed choice. `jadpo check` judges the date
  against today, and `jadpo build` against the commit's date, so rebuilding a
  merged revision is never blocked by a date passing.

The compiler can't see whether a flag has sat at 100% or 0%. `jadpo flags list`
marks those "ready to remove": every caller has had one value for seven days.

### Removing a flag

`jadpo flags remove new_checkout --keep true` rewrites your source as if the flag had always been
`true`:

- Each read becomes `true`, and the branch that can no longer run goes.
- The declaration goes. `flags { }` stays when its last flag goes.
- A test that gave the flag the removed value and reached a read goes too,
  since it tested the branch that has gone. So does one that left it at a
  `default:` that is removed.
- A test that gave it the kept value loses only that line.

The command lists every change file by file. A removal whose result wouldn't
check is undone, so the project always checks after it. The flag's row in the
database is left, and a row no flag has is never read. The tables stay until
you drop them ([Removing](#removing)).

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

[Limit how often a route is
called](../guides/14-limit-how-often-a-route-is-called.md) does the whole job,
start to finish.

A rate limit caps how many requests a caller may make in a period. Every route has limits by
default, so you write nothing to get them:

| Limit | Applies to |
|---|---|
| 600 a minute | Each signed-in caller |
| 120 a minute | Each address, on routes open to anyone |

[A page](22-pages.md#drawing-pages) counts as one request each time someone opens it or presses
something on it, however many routes it calls. A route's own `rate_limit:` still counts every call.

A refused request gets the built-in `rate_limited` failure: a 429 with a `Retry-After` header
([Rate-limited requests](07-http.md#rate-limited-requests)).

To change a limit, write `rate_limit:` on a route. Here a public form allows five requests a minute
from each address.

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

| Line | What it does |
|---|---|
| `authentication: RouteAuthentication.none` | Anyone may call the route, without signing in. |
| `rate_limit: {` | Replaces the default limits for this route. |
| `requests: 5` | How many requests are let through. |
| `within: 1m` | The period they are counted over. |
| `by: RateLimitKey.ip` | Counts each address separately. |

The rest is an ordinary route. These are the parts it uses.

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

- `requests:` is a whole number of at least 1.
- `within:` is whole seconds from `1s` to `24h`. A longer allowance is a plan's limit, which is your
  app's data ([What isn't built in](#what-isnt-built-in)).

Anything else is `route.rate_limit_invalid`. On Workers, Cloudflare's binding counts only windows of
10 or 60 seconds, so a longer one there needs a Redis store
([Counting on Workers](#counting-on-workers)).

You can also set the default for all of an API's routes, the same way, in `app.jadpo`:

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
([Rate-limited requests](07-http.md#rate-limited-requests)).

Every route shows what it is limited to, in its OpenAPI entry (`x-jadpo-rate-limit`) and
in `jadpo routes`: its own limit, its API's or the default one. The routes Jadpo answers itself show
their own, a magic link's sends and wrong codes among them. Each store's
[upload and download addresses](#uploading) show the default.

A route test never gets a 429 for these limits, since its host counts nothing. You see a limit on
`jadpo dev` and in a deployable. A route test does see a magic link's send limits, which are counted
in the database.

### What a limit you write changes

A limit you write replaces the default limits, so it can loosen them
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

A route may need no limit of Jadpo's when something else already limits it,
such as one only your own services call through a gateway that counts them.
Write `rate_limit: none` on the route:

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

On an API in `app.jadpo`, `rate_limit: none` turns the limits off for its routes that write none of
their own.

- **A person accepts it.** Turning a limit off lets a caller send as many requests as they like, so
  `jadpo check` fails until an acceptance lists it: `"main POST /restocks":
  PolicyChange.rate_limit_removed`, or `main: PolicyChange.rate_limit_removed` for an API
  ([Acceptances](18-records-and-manifest.md#acceptances)).
  - A new route or API that says it needs the acceptance too, since without it it would have the
    default limits. In a first commit, with nothing to compare, it is a notice
    ([What a first record holds](18-records-and-manifest.md#what-a-first-record-holds)).
  - The API record writes `rate_limit none` under the route, or under the API's
    own `api main` entry. Putting a limit back needs no acceptance.
- **What stays.** A request whose credential is refused still counts against its address's default
  allowance, so turning a limit off never makes guessing a credential cheaper. A route's own limit
  still stands in an API whose limits are off. The routes Jadpo answers itself, a route's
  `…/confirmation` among them, keep their own limits, and none of theirs can be turned off.
- **What it shows.** OpenAPI's `x-jadpo-rate-limit` is `"none"` in place of the limit, and `jadpo
  routes` says `none` (`"rate_limit": "none"` with `--json`).

`none` is the whole value: anything else that isn't a block is
[`route.rate_limit_invalid`](../errors/route.rate_limit_invalid.md).

### Who is counted: `by:`

`by:` says what a limit counts requests by:

- `RateLimitKey.caller`, the default, counts each signed-in caller
  separately, or each address when the caller isn't signed in.
- `RateLimitKey.ip` counts each address.

The address is the client's address as your app finds it ([Client
addresses](10-configuration-and-time.md#client-addresses)), by default the one
the connection comes from.

- **Behind a proxy or load balancer of your own,** name the header that proxy
  sets, so the limits count each client, not the balancer.
- **An IPv4 client** is counted by its address.
- **An IPv6 client** is counted by its /64, the smallest block a network hands
  one subscriber, so moving to another address in its own block doesn't get it
  a fresh count.

The magic-link routes Jadpo generates
([Magic links](08-identity.md#magic-links)) are limited by address
without you writing anything.

### Where the counts are kept: `rate_limits: { store: }`

By default each server counts in its own memory, so with three servers a client can get three
allowances. To give a client one allowance however many servers its requests reach, name a store the
servers share. That is Redis, natively and on Workers ([The Redis driver](#the-redis-driver)):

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

- `cache: { driver: Driver.redis … }` is a connection to a Redis-compatible service, whose address
  comes from a setting.
- `rate_limits: { store: cache }` makes every server count there.

The store must be a connection with `driver: Driver.redis` or `driver:
Driver.cloudflare_rate_limits`. Anything else is `rate_limits.store_invalid`.

If the store can't be reached, each server counts in its own memory, so limits
stay roughly right and no request fails ([When it can't
count](#when-it-cant-count)). [Caches](05-data.md#caches) follow the same rule.

The same store also holds provider rate limits, a package's limits on calls to its own API
([Calling](11-integrations.md#calling)). Your servers then share one count of calls to a provider,
rather than each spending the whole allowance.

On Cloudflare Workers, a Worker's instances share no memory, so a
deployable built for Workers that serves an API must name a store, or
the compiler refuses it (`rate_limits.store_required`). The next section
shows the store Workers uses.

### Counting on Workers

On Workers you can count in Cloudflare's own rate-limiting binding:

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

| Line | What it does |
|---|---|
| `driver: Driver.cloudflare_rate_limits` | Counts in Cloudflare's binding. It runs only on Workers. |
| `namespace: 1001` | The first of the namespace ids in your Cloudflare account that its bindings take. |
| `store: limits` | Counts the app's rate limits there. |
| `target: Target.wasm` | Builds `edge` for Workers. |

**One binding for each limit.** A binding counts one limit over one window:
`LIMITS_120_PER_60S` counts 120 a minute, and a route's `requests: 5` `within:
1m` is `LIMITS_5_PER_60S`. Two routes with the same limit share a binding and
still count apart. The bindings are numbered from `namespace:`, in order of
window and then of requests, and `jadpo build` writes each into the Wrangler
file's `ratelimits`.

**Only windows of 10 or 60 seconds.** A limit with any other window, such as `within: 1h`, is
`rate_limits.window_unsupported`. A Redis store counts any window on Workers
([A Redis store on Workers](#a-redis-store-on-workers)).

**The count is approximate.** Cloudflare keeps a count in each of its locations
and shares it only after a delay, so a client gets well past the number you
wrote before the first 429. At small numbers, such as 10 a minute, a limit
barely holds ([What the binding promises](#what-the-binding-promises)). It
guards against a flood of requests. A Redis store keeps one count for every
instance while it can be reached; when it can't, each instance counts in its
own memory.

**When a limit must hold exactly,** such as a number of free trials or of jobs
waiting, it is your app's own data: count it in a record in your database,
where a transaction keeps the count exact. A counter in a Durable Object isn't
built.

**What a refused client is told.** To try again after the window's whole
length, since the binding says only whether a request is within the limit.

**When the binding fails.** If the Worker hasn't got a binding, or the binding
throws or doesn't answer within 500 ms, the instance counts in its own memory
instead. That is logged once for each instance, and no request fails for it.

[Rate limits on Workers](#rate-limits-on-workers) has the details.

### What a limit doesn't promise

A limit is per caller or per address. It isn't a budget: `by:` has no value that counts all callers
together, so a client with many addresses gets the allowance many times.

A route that starts expensive work, or calls a model and spends money each
time, needs a cap of its own as well. That is a limit on the work waiting, kept
in your data, or for a model the AI budget's `over_budget`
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

This topic says which services can hold a cache and what a cache may hold. To
add one, and for how its copies stay current, read [Caches](05-data.md#caches).

### Redis-compatible services

Upstash, Valkey, Amazon ElastiCache and Redis itself all use [the Redis
driver](#the-redis-driver), on the native target and on Workers. That topic
lists each service's settings.

### `Driver.memory`

`Driver.memory` keeps a cache in each server's own memory. It takes no setting.

- **With one server** you may use it in production. `jadpo check` reports it as
  `connection.memory_cache` until you decline it with a reason.
- **With several,** each has its own cache, emptied on every restart. A change
  one server clears is still served by the others until their entries reach
  their `keep:`.
- **On Workers** it is `deployable.target_unsupported`, because a Worker keeps
  no memory between requests.

### Cloudflare KV

Cloudflare KV isn't a cache driver. A change to KV can take a minute to
reach every location, so an entry you invalidated could still be served.
An app that wants KV calls it as a package.

### What a cache may hold

A cache holds only what is harmless to lose:

- cached records and query results;
- route rate limits;
- provider rate limits shared across servers.

It never holds idempotency keys, webhook de-duplication, sessions, OAuth
grants, poll state, schedule leases, batch positions, the records of a
multi-step call or the outbox. Each of those must survive a restart, so each
lives in a database. Naming a cache-only store for one of them is a compile
error naming the feature.

## Files
<!-- topic: files -->

[Export records to a file](../guides/18-export-records-to-a-file.md) writes a
file your app makes, start to finish.

To keep a file, such as a price sheet a supplier sends, give an entity a
field of type `File`. The record holds the file's key, name, size and
type. The bytes live in a store of files: a folder on your server
([the disk driver](#the-disk-driver)) or a bucket ([the S3 driver](#the-s3-driver)).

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

- `sheets` is your name for the store.
- `Driver.disk` keeps it in a folder on the server.
- `path:` is that folder.

`domains/bakery/entities/price_sheet.jadpo` keeps a file in that store:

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

| Line | What it does |
|---|---|
| `sheet: File {` | A field that holds a file. |
| `store: sheets` | Keeps its bytes in that connection. Two folders are two connections. |
| `max_size: 5mb` | The largest file the field accepts. You must write it. |
| `types: [FileType.csv]` | The file types it accepts. Leave it out and any type goes. |

Every write checks all three ([What a write checks](#what-a-write-checks)).

### Writing a file your app makes: `put`

Your app writes a file with `attempt sheets.put(bytes, FileType.csv)`, which
returns a `File` to store in a field. Here a supplier's prices arrive as text,
and the action keeps them as a file.

An action's parameter is always a named type, so the text has one.
`domains/bakery/types/sheet_text.jadpo`:

```jadpo check project=files-put file=domains/bakery/types/sheet_text.jadpo
/// A price sheet as a supplier sends it.
type SheetText = Text {
    min_length: 1
    max_length: 100000
}
```

A store can have no room left, so the action needs a failure to answer with. It has to be of kind
`unavailable`:

`domains/bakery/failures/sheet_not_kept.jadpo`:

```jadpo check project=files-put file=domains/bakery/failures/sheet_not_kept.jadpo
/// The sheets store had no room for a sheet.
type SheetNotKept = Failure {
    kind: FailureKind.unavailable
    message: "There was no room to keep the sheet."
}
```

`domains/bakery/actions/keep_prices.jadpo`:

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

| Line | What it does |
|---|---|
| `use app { sheets }` | Imports the connection `app.jadpo` declares. |
| `encoding.to_utf8(sheet_text)` | Turns the text into bytes. |
| `attempt sheets.put(…, FileType.csv)` | Keeps the bytes in the store, before the action reads or writes anything. |
| `storage_full: SheetNotKept` | Says which failure the caller gets when the store has no room. |
| `sheet: sheet` | Keeps the file on the record. |

- **Put before you write.** `put` is an outside call, so you make it before the
  action's writes, while no transaction is open ([Outside calls hold no
  transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).
- **With several changing calls** in one action, it is a keyed step like a
  provider call, so a rerun writes the same object again ([Several changing
  calls in one
  action](12-jobs-and-events.md#several-changing-calls-in-one-action)).
- **Bytes never attached to a record** are deleted after a day.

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

How you read a file depends on what you want from it:

| You want | Use |
|---|---|
| The whole file, to pass on to a provider | `store.read(file)`, which gives [`FileContents`](02-values-and-types.md#other-built-in-types) ([`store.read(file)`](#storereadfile)) |
| The rows of a CSV, TSV or JSON file, of any size | The batch helpers `csv.read`, `csv.write`, `tsv`, `json_lines`, `json.read` and `json.write` ([Batches](12-jobs-and-events.md#batches)) |
| A single JSON document already in memory, such as a request body or a provider's answer | `json.read(text, as:)` |

- `store.read` holds the whole file in memory, so it is capped. Reading a field
  whose `max_size` is over 10 MB is a compile error pointing at the format
  helpers or `batches.each`. The format helpers don't accept a `FileContents`.
- There is no loop over a file's rows, and no parse of a whole file into a list.
  [Data formats](19-standard-library.md#data-formats-json-csv-tsv-and-json-lines) lists the helpers'
  operations.
- They read a file the same way whatever store it came from. To read a
  provider's CSV report, put it in a store first.

Media services, such as Cloudinary and Uploadcare, are ordinary packages.
You call them through their own operations, because they can't do the whole
`files` job.

### Files in development and tests

`jadpo dev` keeps every store's files in a folder under `.jadpo/files/`,
whatever the store's driver, so nothing leaves your machine. A test keeps
them in memory
([The disk driver in `jadpo dev`](#the-disk-driver-in-jadpo-dev)).

### Deleting and erasing

Delete the record, or clear the field, and Jadpo deletes the bytes once the
change has committed. You write nothing for it.

A `File` field can be marked `personal:`. Erasure and retention then
reach it like any field ([Personal data](15-personal-data.md)).

Bytes go only once no record holds them, and never before the change
that let go of them has committed:

- **What lets go of a file.** Deleting its record, a cascade included; clearing
  its `File` field or setting it to another file; and taking a `File` out of a
  structured field, a `List<File>` or an object's, however deep. A lifecycle's
  `delete` that only hides the record still holds the file.
- **A file in two records.** A `File` copied into a second record is held
  twice, and its bytes stay until both let go.
- **When.** The commit that leaves a file held by no record also keeps an event
  in the outbox, since an action writes only one store ([One store per
  action](06-reads-and-writes.md#one-store-per-action)). Its delivery deletes
  the bytes, retried like any delivery, so a crash after the commit doesn't
  leave them behind. A change that leaves no event, such as a purge, is found
  within a minute.
- **Bytes a put kept.** Bytes no record holds a day later, such as those of an
  action that failed after its `put`, are deleted.
- **Never held again.** Once its bytes are being deleted, a `File` can't be
  kept in a record: a write that tries stops with a fault, keeping nothing.
- **A column or table dropped.** A retired `File` column's rows, and a retired
  table's, still hold their files. A migration that drops the column or table
  lets go of each in the same transaction. The bytes no record holds any more
  are then deleted, as long as a `File` field still names their store of files
  ([Removing data](05-data.md#removing-data)).
- **Several databases.** When fields in entities of two databases name one
  store of files, the bytes go only once neither database holds the file. While
  one of them is letting go, a write in the other that would keep the file
  stops with a fault. If the other still holds it, the bytes stay until it lets
  go too. A `put` records its file as held by none in the database of the first
  entity, by name, whose field names the store.

### The disk driver

`Driver.disk` keeps files on the server's own disk. It suits an app that runs
on one server, since a second server wouldn't see the files. It works in
production on the native target only.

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

- **`path:`** is the folder the files are kept in, written in full with no `.`
  or `..` in it. It can't be inside the project's own folder, or lead there
  through a link, where git, `jadpo build` and `jadpo dev` would reach the
  files. Any other is
  [`connection.disk_path_invalid`](../errors/connection.disk_path_invalid.md).
- **`free_space_floor:`** is the share of the disk kept free, a percentage from
  `0%` up to, but not, `100%`, 5% by default. A put, an upload or a join that
  would leave less free answers `storage_full` and writes nothing, so imports
  and the database aren't starved of space. The floor is a [monitoring
  threshold](#thresholds-across-requests).

What the driver does with the folder:

- **Making it.** As a deployable starts it makes the folder, readable by the
  app's user only, when it is missing. It doesn't build a store whose folder
  other users can write to, since they could plant files it reads, nor one with
  no `path:`. Such a store is listed in `runtime.started`'s `unbuilt` and
  answers `misconfigured` when used.
- **Files never change.** Each is kept under a key the runtime generates, a
  UUID sharded into two directory levels, never one derived from a file's name.
  The driver refuses any key that doesn't match its own pattern, follows no
  symbolic links, reads only a regular file, and writes folders and files
  readable by the app's user only.
- **The erasure log.** A store named by `privacy: { erasure_log: }` keeps a
  file for each person erased, under `erasure-log/`, which no file's key can
  name and nothing deletes ([What erasure doesn't
  rewrite](15-personal-data.md#what-erasure-doesnt-rewrite)).
- **Exports.** A store named by `privacy: { exports: }` keeps a person's encrypted export under
  `privacy-exports/`, which no file's key can name, until its link is used or ends
  ([Exports](15-personal-data.md#exports)).
- **Commands.** `jadpo files ls`, `show`, `get`, `put` and `copy` reach the
  store's folder on the server, or `jadpo dev`'s copy with `--dev`. To move off
  one server, `jadpo files copy /var/lib/acme/uploads uploads` copies its files
  and its erasure log into another store ([`jadpo
  files`](14-tooling.md#jadpo-files)).
- **In the manifest.** Each deployable that reaches a disk store lists it as its `one_server`
  ([The manifest](18-records-and-manifest.md#the-manifest)).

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

| Line | What it does |
|---|---|
| `driver: Driver.s3` | Keeps files in a bucket. |
| `host: config.uploads_host` | The service's whole address, with `https://` and nothing after its name. `http://` is only for this machine. |
| `region: "auto"` | The bucket's region, as the service names it. Text or a setting. |
| `bucket: "acme-uploads"` | The bucket's name. Text or a setting. |
| `credential: {` | The access key and its secret, from settings. |

`config.jadpo` declares the settings. The secret one is `secret: true`, so code
never sees it and no log holds it:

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

There are no presets. Each service is the driver with its own settings:

| Service | `host:` | `region:` |
|---|---|---|
| Cloudflare R2 | `https://<account>.r2.cloudflarestorage.com` | `auto` |
| Amazon S3 | `https://s3.<region>.amazonaws.com` | the bucket's region |
| Backblaze B2 | `https://s3.<region>.backblazeb2.com` | the bucket's region |
| DigitalOcean Spaces | `https://<region>.digitaloceanspaces.com` | the region, `nyc3` |
| MinIO | `http://localhost:9000`, or its `https://` address | `us-east-1`, unless it was set up otherwise |

**How files travel.** Downloads and uploads don't pass through your app. A
download link is a presigned `GET` to the service, and an upload slot's address
is a presigned `PUT`, so the file goes between the client and the bucket. For a
browser client, set the bucket's CORS settings to allow it. `put`, `read` and
an export's pieces do go from your app to the service. Every request is signed
with AWS Signature Version 4.

- **Signed addresses are the service's.** What refuses one, an expired or
  altered address among them, is the service's own answer, not Jadpo's, and a
  download's headers are the ones the link asks the service to send.
- **What's checked at the attach.** A presigned address can't check a body as
  it arrives. So a body over `max_size:`, one of a type its field doesn't take
  and one sent compressed all reach the bucket and are refused at the attach,
  `422` `invalid_value`, nothing kept in the record. The bytes are never
  promoted to the file's key, and are deleted after a day as any never-attached
  upload is.
- **Files never change.** A whole upload waits under its slot and is copied
  into the file's key by the attach, so a slot's address, still good until its
  15 minutes are up, can't change a file already attached.
- **Files in parts.** Each part goes to `PUT
  /files/<store>/uploads/<token>/parts/<n>`, as on the disk. Here that address
  answers `307` with the presigned `UploadPart` the part's bytes go to, so the
  client only has to follow it and resend. The first part's
  `Content-Disposition` and `Content-Type` are read at the redirect.
- **Hashes.** A file a client uploads has no hash of its own on this driver,
  since nothing reads its bytes on the way in; the service's own `ETag` serves a
  download's ranges and `If-Range`.
- **Exports.** An export's pieces are joined into one file by reading each
  and sending it on as equal parts, which every S3-compatible service accepts;
  a Worker reads the pieces through its subrequests, so a Worker holding very
  many pieces of a very large export can run out of them.

To move files between stores, use `jadpo files copy`
([`jadpo files`](14-tooling.md#jadpo-files)).

### Downloading

To let a client download a file, pick its `File` field in an `Output`. The
client gets a signed link valid for five minutes, with the file's name, size
and type. The read has already passed policy, field restrictions included, so
there is no separate download operation to protect. A `File` in a failure's
`client:` field goes out the same way.

The link goes out as an object. `url` is relative, since your app's own
origin serves it:

```json
{ "url": "/files/sheets/eyJrIjoi…", "name": null, "size": 1234, "type": "text/csv" }
```

`name` is `null` for a file `store.put` made, which has no name of its own. A
person's [export](15-personal-data.md#export) holds the same object for each
`File` field it reaches.

**What a client should do.** Ask for a new link rather than keep one, and don't
put a link where the file's name shouldn't be seen, since it holds the name.

**What a link opens.** One file in one store. `<link>` in `GET
/files/<store>/<link>` is a signed value naming the file, what it holds and
when the link expires, so answering one reads no record.

| The link | Answer |
|---|---|
| Altered or expired | `403`, `link_invalid` or `link_expired` |
| To a file whose bytes have gone | `404` `file_not_found` |

These answers count against the default rate limits as any request does, and so
does a file that isn't a picture. A link that opens a `png`, `jpeg` or `webp`
is counted apart, up to 2,400 a minute for each address, since a page's
pictures load with it. A route that repeats its answer for an `Idempotency-Key` repeats the link it
first gave, which may have expired by then.

**On the disk driver** your app serves downloads from its own origin:

- **Ranges.** It answers single-range `Range` requests and `If-Range`, with an
  ETag from the file's hash. A `Range` that isn't one well-formed range of
  bytes, a list of several among them, is ignored, so the whole file comes. A
  well-formed range past the end of the file is `416`. A file kept before files
  were hashed has no ETag, and a `Range` with `If-Range` is then answered
  whole.
- **Memory.** It reads in fixed sizes, so a 2 GB download uses the memory a 2 KB one does.
- **Safety headers.** Every download is sent with `Content-Disposition:
  attachment` (except for `png`, `jpeg` and `webp` images, which are `inline`),
  `X-Content-Type-Options: nosniff` and `Content-Security-Policy: sandbox`.
- **Its name.** The client's file name only ever goes in `filename*` (RFC
  6266). A file with no name is saved as `download.` and its type's extension.
- **The signing key.** Each store has its own: 32 random bytes in `link-key` in
  its folder, readable by the app's user alone. It is made the first time a
  link is needed. Deleting it ends every link the store has given, and the next
  link makes another.

### Not built yet

The rest of this topic is the design for what comes next, and none of it
works today.

#### Image variants and scanning

Both come when an app needs them.

- **Image variants**, such as a thumbnail, are declared on a `File`
  field, `variants: { thumb: 200x200 }`, and made by the runtime over any
  store. The runtime checks an image's pixel dimensions before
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

A page Jadpo draws does this for you ([Sending a
file](22-pages.md#sending-a-file)). To let any other client send you a file, give it an address to send the file to. Files
go straight from the client to the store, so the 1 MB limit on a request body
([What is refused](07-http.md#what-is-refused)) isn't in the way:

1. The client asks for a place to send the file. Your action calls the
   generated `PriceSheet.sheet_upload()`, one for each `File` field of the
   entity, which returns an `UploadSlot`.
2. The client sends the file to the slot's address, `PUT` to its `url`.
3. The client sends the slot's `token` in an ordinary create or update, in an
   `Input` field of type `FileUpload`. A write takes a `FileUpload` for a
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

`domains/bakery/actions/sheet_slot.jadpo` does step 1:

```jadpo check project=files-upload file=domains/bakery/actions/sheet_slot.jadpo
use bakery/entities { PriceSheet }

/// Where a supplier sends their sheet.
action sheet_slot() -> UploadSlot {
    return PriceSheet.sheet_upload()
}
```

`domains/bakery/actions/keep_sheet.jadpo` does step 3. `sheet: input.sheet`
attaches the uploaded file to the new record:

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

`domains/bakery/routes/sheets.jadpo` offers both. The file itself goes to the
address the first one gives, which you write no route for:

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

The slot is an object:

```json
{ "url": "/files/sheets/uploads/upl_eyJrIjoi…", "token": "upl_eyJrIjoi…", "max_size": 5000000 }
```

| Field | Holds |
|---|---|
| `url` | Where the client sends the file. It is relative, since your app's own origin takes the file. |
| `token` | What the client sends back to attach it. |
| `max_size` | The most bytes the address accepts. |

- **How long it lasts.** The address is good for 15 minutes from when it was
  given, and for one file, whose bytes then never change. The token is good for
  as long as the bytes are there, so a slow client can attach after the address
  has expired.
- **Never attached.** Those uploads are deleted after a day ([Deleting and
  erasing](#deleting-and-erasing)).
- **Who may ask.** Asking for a slot needs the `create` or `update` grant on the entity
  ([Asking for an upload slot](09-policy.md#asking-for-an-upload-slot)).

**Sending the file.** The address is `PUT /files/<store>/uploads/<token>`, or,
on the S3 driver, the presigned address the slot's `url` gives ([The S3
driver](#the-s3-driver)). For a field over 100 MB, see [Large uploads go in
parts](#large-uploads-go-in-parts). It answers `204` once the file is kept.

- **Its name.** `Content-Disposition` may give one (`filename*=UTF-8''…`, RFC
  8187), which its signed link and download then use.
- **Its type** comes from its first bytes. `Content-Type` is only ever a hint:
  it settles which text type a file is, when its first bytes could be several
  and the field lists more than one.

These answers count against the default rate limits as any request does.

| What the address refuses | Answer |
|---|---|
| An altered address, or one past its 15 minutes | `403`, `link_invalid` or `link_expired` |
| A body over `max_size:`, at its first byte over | `413` `file_too_large` |
| A body whose first bytes aren't a type its field takes | `415` `file_type_refused` |
| A `Content-Encoding` ([Compressed uploads](#compressed-uploads)) | `415` `content_encoding_refused` |
| A second file to the same slot | `409` `upload_already_sent` |
| A disk that would be left below `free_space_floor:` | `503` `storage_full` |

On the disk driver a client that stops part-way leaves nothing, and a crash
leaves the whole file or none of it.

**Attaching it.** Before the write runs, the runtime checks the `FileUpload`:
that the token is one the field's store signed for that field and no other,
that the file is there, its size, and its type from its first bytes. A mismatch
is `invalid_value`, `422`, and nothing is written. What fits is then held to
the field's settings as any `File` is ([What a write
checks](#what-a-write-checks)).

Asking the store is an outside call, so a write that attaches an upload comes
before the action's first write
([`data.write_before_call`](../errors/data.write_before_call.md)), and the
reads before it are a snapshot ([Outside calls hold no
transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).

### Large uploads go in parts

A field whose `max_size` is over 100 MB gets a slot in parts, on every store.
In place of `url` it holds `part_size`, the size of each part, and `parts_url`,
the address its parts go to. It is good for six hours rather than 15 minutes,
so a large file on a slow connection can finish:

```json
{ "token": "upl_eyJrIjoi…", "max_size": 200000000, "part_size": 16777216, "parts_url": "/files/sheets/uploads/upl_eyJrIjoi…/parts" }
```

The client splits the file into parts of exactly `part_size` bytes, the last
one no larger. It sends each to `PUT /files/<store>/uploads/<token>/parts/<n>`,
numbered from 1, in any order and as many at once as it likes. A part the
connection dropped on leaves nothing, and any part may be sent again, the last
one to finish standing:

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

A part is 16 MiB, unless the field is so large that it would take more than
10,000 parts. Then `part_size` is the whole number of MiB that keeps it within
them. The file's name and claimed type are read from the first part's
`Content-Disposition` and `Content-Type`, and its real type from the first
part's bytes. The token is attached as for any upload.

| What a part's address refuses | Answer |
|---|---|
| An altered address, one past its six hours, or a part number that isn't a whole number from 1 | `403`, `link_invalid` or `link_expired` |
| A slot's own address sent parts, or a plain slot's sent part numbers | `403` `link_invalid` |
| A part over `part_size`, or over what is left of `max_size`, or numbered past the last a field of `max_size` can have | `413` `file_too_large` |
| A first part whose first bytes aren't a type its field takes | `415` `file_type_refused` |
| A `Content-Encoding` | `415` `content_encoding_refused` |
| A part sent once its file is joined | `409` `upload_already_sent` |
| A disk that would be left below `free_space_floor:` | `503` `storage_full` |

**Attaching it** joins the parts, then checks the whole file as any upload is
checked. These are `invalid_value`, `422`:

- a part that hasn't been sent;
- a part before the last that isn't exactly `part_size`;
- a last part that is larger, or empty.

The parts are kept, so the client can send what is missing and attach again.
Joining them on a disk that has no room is `503` `storage_full`. Parts of an
upload never attached are deleted with it after a day ([Deleting and
erasing](#deleting-and-erasing)).

### Compressed uploads

An upload sent with a `Content-Encoding` is refused, `415`
`content_encoding_refused`, before any of it is read.

A gzip file, such as `.csv.gz`, is a file like any other, and only a batch
helper given `max_unpacked_size:` reads what is in it ([Reading
gzip](#reading-gzip)). Going past that size fails the file, so a small upload
can't unpack to gigabytes. Jadpo unpacks no other compression and no archives,
such as zip.

## Audit trail
<!-- topic: audit-trail -->

[Keep a record of who changed
what](../guides/16-keep-a-record-of-who-changed-what.md) does the whole job,
start to finish.

Give an entity an `audit:` section and Jadpo keeps a history of every change to
its records: who made it, when, through which action and request, and each
changed field's value before and after. Without the section, no history is
kept.

Here every change to an invoice is kept for seven years. The period comes from a setting.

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

- `audit: {` keeps the history.
- `retention:` with `after: config.audit_retention` deletes each entry seven
  years after it was written.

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

The action writes no entry itself. This test reads the entry back:

`domains/billing/actions/issue_invoice.test.jadpo`:

```jadpo check project=audit-first file=domains/billing/actions/issue_invoice.test.jadpo migrate=initial
use billing/entities { Invoice }

test "issuing an invoice leaves an entry in its history" {
    var invoice: Invoice = issue_invoice("INV-1")
    var page: Page<AuditEntry> = Invoice.history(invoice.id)
    assert list.map(page.items, entry -> entry.change) == [AuditChange.created]
}
```

`Invoice.history(invoice.id)` is a query Jadpo generates for the entity. It
gives a page of entries, and the last line checks that the only one is the
invoice being created.

- **No change without an entry.** Each entry is written in the same transaction
  as the change, in the same store, a change a delete's cascade makes included.
  Entries are only ever added: nothing in your code changes or removes one.
- **Who made it** is the principal, the signed-in caller. For schedules and
  subscribers it is the application, together with the trace of the request
  that emitted the event, so a change made later is traced back to the click
  that caused it.
- **Values** are kept as canonical text, as `text.from` gives it (`GBP 120.00`,
  `2026-10-25`, an enum's variant by name), or as JSON for a type with no
  single text form. A field no request may touch, `FieldAccess.server_only`, is
  left out.
- **`retention:`** is a `Duration` setting, as every period is ([Where the
  periods come from](15-personal-data.md#where-the-periods-come-from)). It
  names no `since:`, as it is counted from when each entry was written. `audit:
  {}` keeps each entry until its record is erased.

### Reading a history: `history`

`Invoice.history(invoice_id)` is a generated query giving the record's
history newest first, one page of 25 entries at a time. Its `next` is
the cursor for the page after, which you pass back as `after:`.

What a caller gets depends on what they may read. In this app each invoice
belongs to the clerk who issued it, and only that clerk may read its
`discount`.

`principal` and `authentication` in `app.jadpo` say who signs in ([Sign-in and
identity](08-identity.md)):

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

`Invoice.history(invoice_id, after: after)` reads the page after the cursor, or
the first page when it is `none`.

It needs the `read` grant on the record, and leaves out the fields the caller
can't read. So another clerk sees each change to this invoice without its
`discount`. A caller who may not read the record gets an empty page, and so
does anyone once the record has been deleted. A test's call without a caller
reads every entry its `id` has.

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

The first test sees the newest change first: the note, then the invoice being
issued. Each entry lists only the fields that change touched. In the second,
`bea` isn't the invoice's clerk, so `discount` is missing.

A route can't send a history as it is: an `AuditEntry` isn't an
`Output`, so `output: Page<AuditEntry>` is
[`route.output_not_output`](../errors/route.output_not_output.md). An
action builds an `Output` of its own from the entries it reads.

### Retention and erasure

**When an entry goes.** The entity's built-in purge schedule ([The purge
schedule](12-jobs-and-events.md#the-purge-schedule)) deletes each entry when
its retention ends, oldest first. Until then entries outlive their record: a
record your code deletes, or that its own retention or purge removes, leaves
its history. The purge schedule's own deletions and clearings write no entry.

**When a person is erased.** The history of every record the erasure deletes
goes in the same statement ([Erasure](15-personal-data.md#erasure)). In the
history of every record it keeps, each value that was theirs becomes `<erased>`
([Erasure and the records it keeps](#erasure-and-the-records-it-keeps)).

**When a field has its own `retention:`,** its copies in the history go on its schedule
([A field with its own retention](#a-field-with-its-own-retention)). Nothing else changes an entry.

A migration never removes an entry
([Removing data](05-data.md#removing-data)). What an entry holds of a
field retired or dropped since stays until its retention ends, and
`history` leaves it out for every caller, since the field's grants went
with it. The entries of an entity that is gone stay with nothing left to
purge them, so a person accepting its removal is told.

[The permissions report](09-policy.md#the-permissions-report) lists which entities are audited.

The audit trail records changes to data. Who exported or erased a
person, and who read sensitive fields, is kept as log events instead
([Access records](15-personal-data.md#access-records)).

### Sending audit entries elsewhere

Jadpo can also emit each entry as an event, the built-in `AuditEntryRecorded`.
It does when something subscribes to the event or `publishing:` lists it, and
otherwise never.

The event is emitted in the same transaction and travels through the outbox
like any other ([Delivery: at least once, safe to
repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)). It holds
`entity`, the entity's name, `record_id`, the record's `id`, then the entry's
fields. The database stays the record of truth; the event is a copy.

With no audited entity, a subscriber to it is
[`subscriber.event_invalid`](../errors/subscriber.event_invalid.md), and
listing it in `publishing:` is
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

An [audit trail](#audit-trail) keeps the values each change made. Some values
are kept in another form, or for less time. This topic says which, and what
deleting or erasing records does to a history.

| A field that holds | Is kept in the history as |
|---|---|
| Personal data | A keyed hash |
| A sealed value, or a password's hash | Having changed, with no value |
| A file | The file's id, name, size and digest |
| Anything else | Its value, before and after |

### Personal data in a history

A field marked `personal:`, or of a standard type that is personal data
whatever holds it, such as a `PhoneNumber` or an `Email`, is kept in its
history as a keyed hash, as logs keep it
([Marked fields in logs](15-personal-data.md#marked-fields-in-logs)), so the
history shows that an email changed, not what it was.

A [sealed field](15-personal-data.md#encrypted-fields) is in a history as
having changed, with no value before or after, so a history in clear holds
nothing the field sealed.

A `Password` is never in a history, since no record holds one ([How a secret is
kept](19-standard-library.md#how-a-secret-is-kept)). A field holding its
`PasswordHash`, however deep, is treated as a sealed field is. So no history,
no `AuditEntryRecorded` and no route built from one ever carries a password or
its hash.

### Files in a history

A `File` field's entry holds the file's id, name, size and digest, never its
bytes, nor the store and key they are kept under. Its `before` and `after` are
that JSON:

```text
{"id":"0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d","name":"prices.csv","size":18,"digest":"5f0c…"}
```

| Member | Holds |
|---|---|
| `id` | The file's own id, the one its key is made from |
| `name` | Its name, or `null` for a file your app put |
| `size` | Its size in bytes |
| `digest` | The BLAKE3 hash of its bytes, which its ETag is made from |

A `File` inside a structured field, such as a `List<File>`, is kept the same
way however deep. A `File` field marked `personal:` is a keyed hash in the
history like any marked field.

Erasure deletes a file's bytes as it deletes or clears the field holding it
([Deleting and erasing](#deleting-and-erasing)).

### A field with its own retention

A history keeps a field's value no longer than the field's own `retention:` does
([On a field](15-personal-data.md#on-a-field)).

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

- `retention:` on `signup_ip`, with `since: created_at`, clears the field 30
  days after the visitor signed up.
- `audit:` keeps the history of everything else for seven years.

After 30 days `signup_ip` is `none` on the record and in every entry of its
history, which still says it changed.

The purge schedule does both: the run that clears the value on a record clears
it from that record's entries too. Each entry loses its copy once the field's
`since:`, as it was when the entry was written, is longer ago than `after:`,
whether its record is still there or not.

### Deleting a person's records

When your code deletes a person's record, its history is kept, as any deleted
record's is. That is different from erasing the person:

| How the record goes | What happens to its history |
|---|---|
| Your code deletes it | Kept until the history's own `retention:` ends. The delete's entry says which record went, who removed it and when. Erasing the person later doesn't reach it, since the record is gone. |
| The person is erased, and the erasure deletes it | Deleted with it ([Retention and erasure](#retention-and-erasure)). |
| The purge schedule removes it, by its `retention:`, its lifecycle's `purge:` or a cascade from another's | Kept, with no entry for the removal. |
| A lifecycle's `delete` transition hides it | Kept. The record is still there, so the entry is `.updated`. |

In this shop customers are people ([The
person](15-personal-data.md#the-person)). Each order is theirs, deleted with
them, and their feedback is kept without them once they are erased.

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

The order is gone, but its history still has both entries: `cancel_order`'s
delete, then `order_item`'s create.

### Changes a delete's cascade makes

Deleting one record can delete or change others. Each audited record it reaches
gets an entry too, in the same transaction, however deep the cascade goes:

- a record it deletes has a `.deleted` entry, holding its values before;
- a record it keeps, through an `OnDelete.cleared` reference, has an `.updated`
  entry, the reference `none` after.

Each names the delete that caused it: `cause_entity` is the deleted record's
entity, by name, and `cause_id` its `id`. The purge schedule's deletions, and
what they cascade to, write none.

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

The order was deleted and the feedback only updated, and both entries name
Ada's record as the cause. Entries made directly, such as `order_item`'s, have
no cause.

### Erasure and the records it keeps

When an erasure keeps an audited record, anonymised or retained, it keeps the
history too. Each entry still says what kind of change it was, who made it,
when and through which action. Each value that was the erased person's becomes
the text `<erased>`:

- the reference to them;
- each marked field erasure clears on the record, which on a retained record is none.

Every other value stays. No real value can read `<erased>`, since each of these
is a UUID or a hash. The erasure writes no entry of its own, since who erased a
person is an [access record](15-personal-data.md#access-records).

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
    assert list.map(kept_changes, change -> change.after) == ["<erased>", "<erased>", "5"]
    var order_history: Page<AuditEntry> = Order.history(order.id)
    assert order_history.items == []
}
```

The feedback's history still says it was created, with three fields. The
reference to Ada and her name's hash read `<erased>`; its stars stay as
they were.

A copy of an entry already sent as `AuditEntryRecorded` keeps what it held,
as an event does whose field has no retention of its own
([When it runs](15-personal-data.md#when-it-runs)).

## Telemetry
<!-- topic: telemetry -->

Your app can report what it does to a monitoring tool: a trace of each request,
metrics, and logs. It uses OpenTelemetry, the open standard most of those tools
accept, over its protocol, OTLP, as JSON over HTTP.

Nothing is sent until you add a `telemetry:` section to `application { }`. You
write no code for a particular tool: each is an endpoint and a header.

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

| Line | What it does |
|---|---|
| `endpoint: config.telemetry_endpoint` | The collector's address, a `Url` setting. Each signal's path is added to it (`/v1/traces`, `/v1/metrics`, `/v1/logs`). |
| `header: "x-honeycomb-team"` | The header the service reads its key from. |
| `value: config.telemetry_key` | A secret setting holding the key. |
| `send: {` | Which signals go out. |
| `detail: {` | How much of each request is sent. |

Anything else in the section is
[`telemetry.settings_invalid`](../errors/telemetry.settings_invalid.md). The
network report lists the collector's host as `telemetry` ([The network
report](11-integrations.md#the-network-report)).

### `send:`, which signals go out

Leave `send:` out and traces and metrics are sent, with logs from
`LogLevel.warn` up. `logs:` gives the lowest level sent. The logs are the
runtime's own events ([Logging](04-failures.md#logging)):

| Level | Events |
|---|---|
| Error | A fault behind a 500 |
| Warning | An alert |
| Information | A failure that ends a request, and an access record |

### `detail:`, how much of each request

Most requests send only their metrics. `detail:` says which send more:

- **`full_traces:`** lists when a request's whole trace is sent: it failed, it
  faulted, it crossed a threshold's per-request limit, or its path is new to
  this process.
- **`samples:`** says how many ordinary traces each path sends, `per_path:`
  within `every:`, so there is always a normal request to compare a bad one
  with.

The values in the example are what you get by default
([Monitoring](#monitoring)). A request's path is its `path_key` ([Path
IDs](#path-ids)), and one no route took is counted by its method.

### The standard variables

Some hosts set the standard OpenTelemetry variables for you. The runtime reads
them when you leave the settings out:

| Left out | Reads |
|---|---|
| `endpoint:` | `OTEL_EXPORTER_OTLP_ENDPOINT` |
| `credential:` | `OTEL_EXPORTER_OTLP_HEADERS`, comma-separated `name=value` pairs, each sent as a header |

Your app's code can't read either. A deployable whose section has nowhere to
send doesn't start, naming the variable to set.

### What is sent

**Traces.** A trace is made of spans, one for each piece of work, nested as they ran:

- A request has one span, named after its route (`POST /todos`). Under it is
  one for each action (`create_todo`), query (`todos_for_owner`), read, write
  and provider call. The trace is its own, and continues a caller's
  `traceparent` only for a trusted caller ([Trace context and request IDs from
  outside](#trace-context-and-request-ids-from-outside)).
- A schedule's run is a trace of its own, its root span named after the
  schedule (`schedule census`).
- A delivery is a span under the action that emitted its event, in that
  action's trace. It is named after its subscriber (`subscriber remind`) and
  carries the event's type, the delivery's id and the state its record was left
  in.

`detail:` decides when a schedule's or subscriber's whole trace is sent, as for
a request's, each counting as a path.

**Metrics.** Every duration histogram has a bucket at every threshold's duration.

| Metric | Measures |
|---|---|
| `http.server.request.duration` | Each request's duration, by route, status, failure and path |
| `jadpo.run.duration` | Each action's duration, and each schedule run's and delivery's, with `jadpo.kind` `schedule` or `subscriber` |
| `jadpo.query.duration` | Each query's, read's and write's duration |
| `jadpo.provider.calls` | Provider calls and their durations |
| `jadpo.failures` | Failures by code. A schedule's or subscriber's are by `jadpo.name`, as a threshold names it (`home.census`) |
| `jadpo.rate_limit.refusals` | Requests a rate limit refused |
| `jadpo.schedule.delay` | A due run's lateness, its start less its due time |
| `jadpo.schedule.skipped` | Each schedule's skipped ticks, by `jadpo.reason` |
| `jadpo.delivery.waiting`, `jadpo.delivery.oldest_waiting` | The deliveries waiting for each subscriber, and how long the oldest has waited since its event, which a threshold's `oldest_waiting:` reads |
| `jadpo.steps.unfinished`, `jadpo.steps.oldest_unfinished` | The unfinished records of actions with several changing calls, by `jadpo.store` |
| `jadpo.telemetry.dropped` | Payloads dropped [while the collector couldn't be reached](#when-the-collector-cant-be-reached) |

They are sent with delta temporality, one request's, run's or tick's worth at a
time, which a collector adds up.

**Logs.** The runtime's own events at the levels `send:` gives, an alert a tick raises among them
([Watching schedules](12-jobs-and-events.md#watching-schedules)).

**No values from your app's data,** unless you add them. Spans carry names,
identifiers and failure codes, never field values, and a log event's fields
follow the log's rules ([Logging](04-failures.md#logging)). You add a value
with a custom metric's label or `telemetry.note` ([Custom
metrics](#custom-metrics)), and both refuse personal fields.

**Which build and which code.** The build id travels as `jadpo.build`. Each
action's and query's place in the source, its stable identity and its domain's
name are `jadpo.source`, `jadpo.identity` and `jadpo.name`. A monitoring
product turns them into names in your source through [the manifest
protocol](#the-manifest-protocol).

Health checks send nothing. A payload the collector refuses is counted
in the host's log as `telemetry.send_failed` and never sent again. A tick
run as a command of its own sends what it did before it ends.

### When the collector can't be reached

Telemetry never holds up a request, or fails one. It is sent after the
response, and while the collector can't be reached it waits to be sent. So an
installation can run without the internet, or through a collector's restart.

- **What waits.** A payload the collector doesn't answer, or answers `429`,
  `502`, `503` or `504`. It is kept exactly as it would have been sent, and
  never with the credential, which is added as each payload goes.
- **When it is tried again.** After one second, doubling to a minute. Once the
  wait is over, the next request or tick sends what waits, oldest first, 20
  payloads a send, with what is new behind it.
- **Where it waits:**
  - A native deployable keeps it on disk, one file a payload, readable by the
    app's user only. The folder is one of its own for each deployable and
    destination, below the folder `JADPO_TELEMETRY_BUFFER` names, or else
    `jadpo-telemetry` in the system's temporary folder. Every process of that
    deployable sending to the same endpoint with the same credential shares it,
    so a process that starts sends what one before it left.
  - A folder it can't make, or one other users can write to, isn't used. The
    deployable logs `telemetry.unsent_in_memory` with why as it starts and
    keeps its payloads in memory.
  - A Worker keeps them in its isolate's memory, and `jadpo dev
    --export-telemetry` on disk in `build/dev/telemetry/unsent/`.
- **How much.** At most 64 MiB on disk, and 4 MiB in memory. Past that
  the oldest is dropped first, and a payload larger than the whole bound
  is dropped itself.
- **What was dropped is counted.** `jadpo.telemetry.dropped` counts payloads by
  `jadpo.signal` (`traces`, `metrics` or `logs`), and goes once the collector
  takes something again. Meanwhile the host's log says so:
  `telemetry.send_failed` gives how many sends failed, how many payloads wait
  and how many were dropped, with the endpoint's origin and never a header.

### Trace context and request IDs from outside

A trace can follow a request from one of your apps into another. For that, each
app lists the others it trusts in `trusted_apps:`. Here this app continues the
traces of two services:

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

`trusted_apps: ["orders", "billing"]` names each service by its `subject:`, as
text ([Services](08-identity.md#services)). Here that is `Service.name`.

Every request gets Jadpo's own `request_id` and trace, whatever its caller
sends, so a caller can't choose which trace a request joins or make two
requests share an id. What a caller sends about its own trace is kept beside
them:

- **A trusted caller's `traceparent` is continued.** The request must sign in
  with the service's key, or the token its key was exchanged for, on a route
  that signs its caller in. It is then a span of the trace its `traceparent`
  names, so a request through several of your apps reads as one trace.
- **Anyone else's is linked.** The request starts a trace of its own, and its
  root span carries a span link to the trace its `traceparent` named. The
  collector shows the two side by side, and neither can rewrite the other. With
  no `trusted_apps:`, and with no `telemetry:` section, every caller's trace is
  linked.
- **Other schemes' IDs are kept, never merged.** Each is on the request's root
  span, so searching for one in the collector finds every request it came with:

  | Header | Kept as `jadpo.external_id.<source>`, with `<source>` |
  |---|---|
  | `b3`, or `X-B3-TraceId` | `b3` |
  | `uber-trace-id` (Jaeger) | `uber_trace_id` |
  | `X-Amzn-Trace-Id`, its root | `amzn_trace_id` |
  | `X-Cloud-Trace-Context`, its trace id | `cloud_trace_context` |
  | `X-Request-Id` | `request_id` |
  | `X-Correlation-Id` | `correlation_id` |
  | `cf-ray` (Cloudflare) | `cf_ray` |

- **A provider's own request ID goes on its call,** as
  `jadpo.provider.request_id`, which is what the provider's support asks for. A
  package names the header its provider's answers carry one in, and the one its
  webhooks do
  ([`provider.jadpo`](11-integrations.md#how-the-api-is-reached-providerjadpo)):
  Stripe's `Request-Id`, GitHub's `X-GitHub-Delivery`. A webhook's request
  keeps the ID once its signature checks.

A caller can put anything in these headers. So each is read only when it comes
as one line of at most 256 bytes in its own format, and anything else is
refused and never stored. The request is answered as if it hadn't been sent.

| Header | Its format |
|---|---|
| `traceparent` | As W3C Trace Context writes it |
| B3's trace id | 16 or 32 hex digits |
| Jaeger's | Up to 32 hex digits |
| AWS's root | `1-`, then 8 and 24 hex digits |
| Google's | 32 hex digits |
| Cloudflare's ray | 16 hex digits and its data centre |
| `X-Request-Id`, `X-Correlation-Id` and a provider's | 1 to 128 visible characters with no spaces |

#### Jadpo's own calls to the apps it trusts

To send your trace on to another of your apps, name the connection that calls
it, or publishes to it, in `trusted_apps:`. Each call through it then sends
`traceparent`, and the app it calls continues the trace if it trusts this one
in turn.

Here the `orders` app calls the app above through a connection named
`invoicing`, a package made from its API ([Packages from other Jadpo
apps](11-integrations.md#packages-from-other-jadpo-apps)), signed in with the
key `invoicing` gave it:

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

Each app's list names the other, so an `orders` request's trace continues
through `invoicing` as one trace.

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

To count or measure something of your own, declare a metric in a domain's `monitoring.jadpo`
([Project layout](01-project-layout-and-modules.md#project-layout)):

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

Then record it in that domain's actions:

```jadpo check project=telemetry file=domains/billing/actions/complete_checkout.jadpo
use billing/types { SubscriptionLevel }

/// Completes a checkout at `subscription_level`.
action complete_checkout(subscription_level: SubscriptionLevel) {
    telemetry.checkouts_completed.add(1, subscription_level: subscription_level)
    telemetry.note(subscription_level: subscription_level)
}
```

- `metric checkouts_completed = Counter {` declares a metric that counts.
- `by: [subscription_level]` keeps a separate count for each level.
- `telemetry.checkouts_completed.add(1, …)` adds one, giving the level.
- `telemetry.note(…)` adds the level to the request's trace as well.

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

`jadpo dev` exports nothing unless you give it `--export-telemetry`. It keeps
every trace, metric and log on your machine, whatever `detail:` sends, and you
read them with `jadpo traces`, `jadpo metrics` and `jadpo logs` ([Traces,
metrics and logs in
development](17-debugging-and-review.md#traces-metrics-and-logs-in-development)).

## The manifest protocol
<!-- topic: manifest-protocol -->

Telemetry names your code by ids, such as `jadpo.build` and `jadpo.identity`. A
monitoring product turns them into the names in your source when it holds the
manifest of the build that sent them. This protocol is how it is given one. A
product serves it below its telemetry endpoint and reads the same credential,
so you still need only an endpoint and a header.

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

**Reading `jadpo.path`.** You need this only to write a decoder. A path is a
number in mixed radix: its first digit is its remainder by the first radix, and
the quotient holds the rest, read the same way. The digits, in order:

1. The route's place in `routes`. Its radix is how many routes there are.
2. Whether its action ran (2).
3. Its action's frame.

A frame's digits, in order:

1. How it ended (`sites` + 2): 0 ran to its end or returned, 1 plus the site it
   stopped at, `sites` + 1 its entry.
2. The way through its body (`ways`), unless that is 0.
3. For each of its `cuts`, whether that segment was reached (2) and its way (the cut's ways).
4. For each of its `turns`, the set of ways its turns took as bits (2 to the
   region's ways) when it has at most 63 ways, or else its first turn's way
   plus one, or 0 (its ways plus one).
5. For each of its `calls`, whether it ran (2).
6. Each call that ran, in that order, as a frame of its callee. A call to a
   callable already above it has none.

`blocks` holds the body's steps in the order they run, to draw the way. Block 0
is the body's, and each step names the blocks it holds by number:

| Step | Holds |
|---|---|
| `site` | Its `line`, its `kind` and what it `names` |
| `if` | Each arm's `condition` block and way, and its `else` |
| `match` | Its `subject` block and a way for each arm |
| `right` | An `and` or `or` whose right side holds a choice: its `left` block, then the `add` working out its right side's `block` adds |
| `loop` | A `for`'s body, or an `inline` function's, with its `region`, its `block` and what a `return` inside it adds as it `leave`s through it |
| `return`, `cut` | Where the way ends or is cut |

A way has its `branch`, `line`, `add` and `block`. At each choice, the way
taken is the one whose `add` is the largest at most what is left of the body's
way, and its `add` is taken off. Counts past 2^53 are written as decimal text.

**Testing a product.** `jadpo manifest protocol <endpoint>` is the protocol's conformance test.
A monitoring product runs it in its own CI against its own endpoint,
needing only `jadpo` at the release it targets. It sends a sample build
whose id no build has, `b_000000000000`, and checks every answer above:
the first manifest is kept, one naming another build and one that isn't
a manifest are refused, and an unknown build isn't found. With
`OTEL_EXPORTER_OTLP_HEADERS` set, it sends that credential, and a request
without it must be refused.

### Who may read the telemetry

A monitoring product can show your staff only the telemetry their role may see.
The manifest carries the app's roles and what each may see, read from the app's
own [policy](09-policy.md), so the product needs no permission system of its
own.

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

**What a product shows.** To a holder of a role: the spans whose
`jadpo.identity` it sees, the metrics naming those (`jadpo.name`, or the
route's `http.route`), and the logs of the requests whose routes it sees. What
names nothing the role sees is for the product's own operators.

**Roles held in a record,** such as a company's editor, see nothing and aren't
listed. Telemetry carries no record or tenant, so such a role would see every
company's requests.

**Signing in.** How a reader signs in to the product, and which role they hold
there, is the product's. The manifest carries no one's membership.

## Path IDs
<!-- topic: path-ids -->

When a request fails or is slow, its path ID tells you which way it went
through your code: the route, each action and function it entered, and each
branch taken inside them. Every request records one, and you write nothing for
it.

### `path`

`path` is a number. `jadpo path <build> <path>` draws the route from the number
alone, with no recorded data ([`jadpo path`](14-tooling.md#jadpo-path)).

Here a lobby refuses to welcome nobody, and asks a function for its salutation:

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

Each line under a frame is a choice, a call or where the frame ended, with the
line of source it took:

- an `if` gives the arm taken, or says no condition held;
- a `match` gives its arm;
- a loop gives the ways its turns took;
- a query or a write gives its name.

A frame that stopped says where, and nothing after it is drawn, as for the request from `Nemo`:

```text
$ jadpo path dev 86
POST /lobby  path 86 · pk_3df0b27971c13a61 · build dev
  route     domains/lobby/routes/lobby.jadpo:9
  action    welcome_guest           domains/lobby/actions/welcome_guest.jadpo:13
    if        :14  if (guest.name == "Nemo") {
    stopped   :15  reject NoGuest
```

`dev` is the build `jadpo dev` runs, its project as it is now. Any other build
is a deployable's build id, which this source must make.

The number uses Ball–Larus path numbering, which gives each path without loops
through a callable its own small integer, at little cost to record. It is
written in decimal, as text, since it can pass 64 bits. [The manifest
protocol](#the-manifest-protocol) says how to decode one yourself.

### `path_key`

`path` changes from build to build. `path_key` lets you compare the same path
across builds: "p95 of this path since Tuesday's deploy". It is `pk_` and
sixteen hex digits, a hash of the stable identities on the path ([Stable
identity](18-records-and-manifest.md#stable-identity)), each declaration's
content and the way it went.

- An edit inside a declaration on the path changes its key, because the path changed.
- A route added elsewhere changes `path`, which counts the routes, but not `path_key`.

### Loops and recursion

A `for` body records which inner paths ran, not how many times: the set
of ways its turns took, for a body with up to 63 ways, or its first
turn's way for one with more. A call made again from the same place, in
a later turn, isn't recorded again. A recursive call records the path of
its first entry.

### Where path IDs go

Both are:

- on the root span, as `jadpo.path` and `jadpo.path_key`;
- on the request's duration metric, `http.server.request.duration`;
- on every failure and fault event, as `path` and `path_key` ([Logging](04-failures.md#logging));
- shown by `jadpo trace`.

A path ID says which way a request went, not how long it took or what it
carried. Those come from the trace ([The request timeline in `jadpo
dev`](17-debugging-and-review.md#the-request-timeline-in-jadpo-dev)).

**Comparing two ways through your code.** Each has its own series of durations.
So you can see the p95 of the new checkout's path beside the old one's, since a
flag's values take different ways. The compiler knows every path, so the series
can't grow without bound. In development, `jadpo metrics --path` adds up one
path's ([Traces, metrics and logs in
development](17-debugging-and-review.md#traces-metrics-and-logs-in-development)).

**Telling failures apart.** Two failures at the same line reached from
different routes keep different paths. A path also shows the branches that ran
and finished before the failure, which a stack no longer holds. `detail:`'s
`Trace.new_paths` and `samples:` count paths by `path_key`
([Telemetry](#telemetry)).

**Which requests carry them.** A request a route answers, and a webhook's. A
request no route takes, a `404` or a health check, carries neither. A webhook's
route isn't one your app declares, so its places come after the routes: one for
each connection receiving webhooks, then one for each action its `replies:`
names, whose frame the path draws as a route's action's ([Webhooks that need a
reply](11-integrations.md#webhooks-that-need-a-reply)).

## Monitoring
<!-- topic: monitoring-thresholds -->

A threshold says when something your app does is too slow, too frequent
or failing too often, such as a route's p95 duration. You declare
thresholds in your app's source, so they are reviewed with the code and
versioned with each build.

`jadpo check` holds each threshold to what it watches and writes alert rules
for your monitoring tool. The alerts come from that tool, once
[`telemetry:`](#telemetry) sends it your app's metrics and you load the rules.

### Writing a threshold

A domain's thresholds go in `domains/<domain>/monitoring.jadpo`. This example
builds on a project from [`jadpo new`](14-tooling.md#jadpo-new), which has a
`hello` domain with an action called `greet` and a route, `POST /hello`, that
runs it. Add this one file:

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

| Line | What it does |
|---|---|
| `use hello/actions { greet }` | Imports the action to watch. |
| `/// Working out a greeting stays quick.` | Says what the threshold protects. It is the summary of the alerts made from it. |
| `greeting: {` | Your name for the threshold. |
| `watches: greet` | What it watches. |
| `p99: 50ms` | 99 of every 100 runs should take at most 50 ms. |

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
  routes` prints it, placeholders by name;
- `watches:` names an action, query, schedule or subscriber, imported
  like any name the file uses.

Its limits, each an upper bound:

| Limit | Kind | Watches | Value |
|---|---|---|---|
| `duration:` | Per request | Anything | The longest one request or run may take; a route's is shorter than its `deadline:` |
| `queries:` | Per request | All but a query | The most queries one may run |
| `p50:`, `p90:`, `p95:`, `p99:` | Across requests | Anything | That share of the requests within `within:` takes at most this long |
| `server_failures:` | Across requests | Anything | The share within `within:` that may end in a fault or a failure of a kind answered with a 5xx: `unavailable`, `timed_out`, `outcome_unknown`, `misconfigured` or `internal_fault`; never one a client caused |
| `oldest_waiting:` | Across requests | A subscriber | The age its oldest waiting delivery may reach |

`within:` is the window the across-request limits are judged over, a whole
number of minutes, hours or a day from `1m` to `1d`, and `5m` when left out. A
percentile is no shorter than a lower one beside it, and `server_failures:` is
above `0%` and below `100%`.

A threshold that names nothing in its domain is
[`threshold.subject_unknown`](../errors/threshold.subject_unknown.md). Any
other mistake, such as a limit that doesn't apply to what it watches, is
[`threshold.declaration_invalid`](../errors/threshold.declaration_invalid.md).

A [`jadpo domain split`](14-tooling.md#jadpo-domain) that moves what a
threshold watches takes the threshold with it, and an acceptance reads it there
as kept.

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

A process that crashes loses the requests it hasn't sent yet. This keeps the
volume low without losing anything structural: the compiler knows every path,
so the number of per-path metrics can't grow without bound.

### Thresholds across requests

These judge many requests together: a p95 over a window, an error rate, the
oldest waiting delivery. One server can't judge them for all your servers, so
your monitoring tool does. `jadpo check` writes its rules into
`build/monitoring/`, `prometheus.yaml` and `openslo.yaml`, and you load them
into your tool yourself. They are generated, so make a change in the
thresholds, not in the files.

A tool that reads the build manifest needs no rules, since the manifest carries the same thresholds.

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

- **Loosening needs a person.** Raising or removing a threshold is how an agent
  would silence an alert, so it needs an
  [acceptance](18-records-and-manifest.md#acceptances) and appears in the
  approval report. A new threshold, a lower limit and a higher floor need
  nothing. `jadpo check` compares each threshold with the one of the same name
  on the before side, read from git:

  | Change | Acceptance |
  |---|---|
  | A limit raised, or a longer `within:` | `planning.todo_list.p95: ThresholdChange.raised` |
  | A limit gone | `ThresholdChange.removed` on the limit |
  | A threshold gone, or watching something else | `ThresholdChange.removed` on the threshold, `planning.todo_list` |
  | A disk store's floor lowered | `uploads.free_space_floor: ThresholdChange.lowered` |

- **Per build.** Thresholds belong to a build.
- **Where `queries:` starts.** The query report, `build/report/queries.md`
  ([The `build/` folder](14-tooling.md#the-build-folder)), gives each
  route, action, schedule and subscriber the most queries one request or
  run of it sends. Where no threshold watching it sets `queries:`, it suggests
  one, such as `queries: 2`. Where one does, it names the threshold, and says
  when the limit is below what the code can send.

Each request's duration is measured by the path it took, so each flag
value's way through the code has its own series ([Where path IDs
go](#where-path-ids-go)).

Not built yet: starting values worked out from production, and an agent
proposing changes from production's values through `jadpo`'s `--json`
commands.

## Email
<!-- topic: email -->

[Send an email](../guides/12-send-an-email.md) does the whole job, start to finish.

An app sends an email by declaring what is in it, writing a template for it,
and emitting it from an action. The type and its template sit together in the
domain's `emails/` folder.

Here is the smallest one: a plain-text welcome, in one language, sent when someone signs up.

The email's type, `domains/accounts/emails/welcome_email.jadpo`:

```jadpo check project=email-first file=domains/accounts/emails/welcome_email.jadpo
/// Sent once a user has signed up.
type WelcomeEmail = EmailMessage {
    display_name: Text
}
```

`display_name: Text` is a value the email's text uses. Every email also has
`to:` and `locale:`, which you don't declare.

Its text, `domains/accounts/emails/welcome_email.txt`, named after the type:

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

The action, `domains/accounts/actions/sign_up.jadpo`, sends it:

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

| Line | What it does |
|---|---|
| `emit WelcomeEmail {` | Sends the email, once the action has committed ([Sending](#sending)). |
| `to: user.email` | Who it goes to. |
| `locale: Locale.en_gb` | The language it is written in. |
| `display_name: user.display_name` | Fills the field the template and the subject line use. |

`app.jadpo` says how mail leaves, here over SMTP, and which languages the app has:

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

- `driver: Driver.smtp` with `host:` names the mail server.
- `email: { connection: mail … }` sends every email through it, and `from:`
  gives the sender's address.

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

This adds three things to the email above: a link, an `.html` template beside
the `.txt`, and words from the domain's translations ([Translations as
messages](10-configuration-and-time.md#translations-as-messages)).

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

- `{{ translations.accounts.welcome_heading(name: display_name) }}` writes a
  message in the email's locale. The compiler checks every call and placeholder
  against the message types and the email's fields.
- `<a href="{{ sign_in_link }}">` puts the new field in a link.
- `dir="{{ locale.direction }}"` sets the text direction, for languages written right to left.

### Sending

You send an email by emitting it. It goes after the action commits, so a
sign-up that is rolled back never sends a welcome. It is retried like any
delivery ([Delivery: at least once, safe to
repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)).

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

The email is rendered when it is sent. Each template is run with the email's
fields and wrapped in the shared layout ([Level 3](#level-3-branding)), the
subject is worded in the email's locale, and each `File` field is read from its
store as an attachment.

### Email in tests

Tests catch mail instead of sending it, whichever connection `email:` names.
Each email is rendered whole once its action commits, so a template that can't
be rendered fails the test.

A test reads what it has sent so far as `email.sent`, a `List<SentEmail>`. Only
a test can read it (`email.sent_context`). Each has:

| Field | Holds |
|---|---|
| `to`, `from`, `subject` | As sent |
| `html`, `text` | The rendered email, `none` without that template |
| `links` | Every link in it |
| `attachments` | Its attachments' file names |
| `sign_in_token`, `sign_in_code` | The sign-in email's token and code |
| `privacy_token` | The privacy address check's token |
| `unsubscribe_token` | A bulk email's unsubscribe token ([Bulk mail](#bulk-mail)) |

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

`email: { connection: postmark  from: config.mail_sender }` in `application {
}` names one connection, and every email goes through it, your app's and
Jadpo's own ([Built-in emails](#built-in-emails)). It is one that fills the
`email` capability ([Capabilities](11-integrations.md#capabilities)):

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

**In the browser.** `jadpo dev` serves the inbox beside the app. Each mail is
shown as HTML and as text, in its locale, with its links working: a magic link
opens the frontend's page, which signs in locally. Each mail also names the
trace of the request that sent it.

**From the command line,** so an agent can follow a sign-up or a privacy
request from start to finish:

| Command | What it does |
|---|---|
| `jadpo email list` | Lists the mail |
| `jadpo email show <id> --json` | Shows one |
| `jadpo email links <id>` | Lists its links |
| `jadpo email open <id> <link>` | Follows one |
| `jadpo email clear` | Empties the inbox |

### Templates

An email has an `.html` template, a `.txt` one or both, named after its
type. An email with neither is `email.template_missing`, and so is a
template that no email type is named after.

Inside `{{ }}` a template may write:

| To write | Use |
|---|---|
| One of the email's fields, `to` and `locale` among them | `{{ display_name }}` |
| Something only when a `Bool` is true | `{{ if (...) }} ... {{ else if (...) }} ... {{ else }} ... {{ /if }}` |
| A value that may be `none` | `{{ if (note != none) }}{{ note }}{{ /if }}` |
| Something for each item of a list | `{{ for item in list }} ... {{ /for }}` |
| Translated words, or a formatted date or amount | Translations and `text.format`, both in the email's locale without a `locale:` |
| The text direction, for a `dir=` attribute | `{{ locale.direction }}`, which is `ltr` or `rtl` in the locale of Jadpo's wording |

### What a template may not do

Templates are strict. Each of these is a compile error:

- a name that isn't a field of the email's type;
- a message that doesn't exist, or a placeholder that is missing or of
  the wrong type;
- a partial that doesn't exist or is given the wrong fields;
- `if` on something that isn't a `Bool`, and `for` over something that
  isn't a list;
- any call other than translations and formatting, and arithmetic or
  building a value (`template.not_allowed`).

A field that no template reads, and no wording of the subject writes, is
`email.field_unused`. It is a judgement call, so a `decline` line above the
field answers it ([Keeping code as it is, with a
reason](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).

### What a template writes out

`{{ value }}` takes text and numbers: `Text`, `PresentationText`, `Int` or
`Decimal`, with numbers written the locale's way. It also takes an enum whose
values have wording ([Enums with
wording](10-configuration-and-time.md#enums-with-wording)). Placeholders follow
the same rule.

Writing anything else out is `template.value_invalid`, which says what to do instead:

| Value | Write it with |
|---|---|
| An `Instant` or `Money` | `text.format` ([What every standard type can do](19-standard-library.md#what-every-standard-type-can-do)) |
| A `Bool` | `if` |
| A list | `for` |
| An object | Its fields, one by one |
| An enum without wording | Wording added for it |

A value that may be `none` is written only where an `if` around it says it is
there:

```text
{{ if (note != none) }}<p>{{ note }}</p>{{ /if }}
{{ if (note == none) }}<p>No note.</p>{{ else }}<p>{{ note }}</p>{{ /if }}
```

`and`, `or` and `not` count too, so `{{ if (note != none and due_on != none) }}`
lets both be written. This is a template's alone: an action uses
[`match`](03-logic.md#match), which gives the value a name.

Values are escaped. HTML goes in unescaped only as the safe-HTML type
`Html` ([Text formats](19-standard-library.md#text-formats)), which is
safe because of how it is built.

### Partials: pieces several emails share

A partial is a piece several emails share, such as a button or a signature.
Declare it as `type Name = EmailPartial { ... }`, with its `.html` and `.txt`
beside it:

- in `shared/emails/`, where every domain's emails may include it;
- or in a domain's own `emails/`, where only that domain's emails may.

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

`{{ include button(label: …, url: sign_in_link) }}` puts the button in, giving
each of its fields once, by name.

- An HTML template includes the partial's `.html`, and a text one its `.txt`.
- The partial is written in the locale of the template that includes it, which
  it gets as its `locale`.
- Its templates follow the same strict rules. They may include other partials,
  but never lead back to themselves.

A partial that doesn't exist, can't be reached, lacks the template it is
included from, or is given the wrong fields is `email.partial_invalid`.

### Attachments

A `File` field on an `EmailMessage` is an attachment, and `File?` is one when
it holds a file. It is read from its store when the email is sent. What a field
may hold, and the name each file goes out under:

| Field | Attaches | Named |
|---|---|---|
| `File` | The file | Its own name. Without one, as every file `store.put` makes is, the field's name and the file's type: `invoice: File` holding a PDF is `invoice.pdf` |
| `List<File>` or `Set<File>` | Each file, in order. A list of lists, all of them | As above, with its place counted from 1: `sheets: List<File>` holding two CSV files sends `sheets-1.csv` and `sheets-2.csv` |
| `Map` | Its values, in the order of their keys | As a list's |
| `FileContents`, the bytes `store.read` gives, or a list of them | The bytes | The field's name, and the type its first bytes say: a PDF's bytes in `terms` are `terms.pdf`. Bytes that say nothing are `application/octet-stream`, named `terms` |

A `FileType.json_lines` file ends in `.jsonl`. No part of a file's key goes out.

**Size limits.** Through a mail package, each `File` field needs a `max_size:`,
and an email whose fields' sizes add up to more than the package's `limits: {
attachments: }` is `email.attachment_limit`. A `FileContents` is kept in the
outbox until the email is sent, as Base64 in its JSON, so `emit` faults on an
email whose JSON is over 64 KB ([`store.read(file)`](#storereadfile)).

**Providers that can't.** One that can't send attachments can still be an
ordinary package, but can't be the `email:` connection.

**Not attached.** A file on a partial, which sends nothing of its own, is
`toolchain.not_built_yet`, since it would compile and never be sent. So is
a file an email's field holds another way, such as a map's key or a field
named through another type. An object or an `ExportSummary` on an email is
read for its other fields, and a file it holds isn't attached.

### The mail health score

Every mail in the dev inbox, and `jadpo email show <id>`, shows what Jadpo's
own checks found and how to fix each problem:

- no plain-text part, content that is only images, or broken HTML;
- links that aren't absolute HTTPS, and link shorteners;
- a subject in capitals;
- more than 102 KB, where Gmail clips a mail;
- bulk mail without a working one-click unsubscribe.

`jadpo check` reports templates that would fail as
[`email.health_problem`](../errors/email.health_problem.md), an error you can
decline ([Keeping code as it is, with a
reason](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).
When SpamAssassin is installed, its open rules are added ([SpamAssassin in the
health score](#spamassassin-in-the-health-score)). `jadpo email check-domain`
compares the sending domain's SPF, DKIM and DMARC records with what the mail
connection needs.

Don't rely on the score. A clean one means the common mistakes are absent,
nothing more. It can't predict whether Gmail, Outlook or any other provider
puts a mail in the inbox, because they use their own filters and the sender's
history, which change constantly. Testing where mail really lands needs
seed-account services outside Jadpo.

### What belongs to the mail package

Everything specific to one provider is the package's own:

- **Per-send values,** such as Postmark's message streams or SES configuration
  sets, are typed settings on the connection.
- **Hosted templates** with variables
  (`postmark.email.send_with_template(...)`), suppression lists and a
  provider's own campaign sends are the package's operations. You call them
  from an action or subscriber in a domain the connection lists, and the same
  connection serves `email:`. Mail sent from a hosted template gets no dev
  inbox entry, no health score and no automatic template check, though your app
  can add a contract case. For bulk mail your app sends itself, see [Bulk
  mail](#bulk-mail).
- **Bounces and complaints** are the package's own webhook events, which you
  subscribe to like any package event. There are no standard ones, so moving to
  another provider means rewriting the bounce subscribers.

### A send whose outcome is unknown

Sometimes a send may or may not have gone out, and the provider has no way to
repeat it safely: Postmark, SES, SendGrid and Mailgun take no idempotency key.
Jadpo then parks it for an operator and never resends it, since a duplicate
receipt isn't harmless ([Retries and giving
up](12-jobs-and-events.md#retries-and-giving-up)). Once the provider shows
whether it went, settle it with `jadpo deliveries resolve`.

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

The SMTP driver sends your app's email through a mail server you name:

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

- **`host:`** is the server's name, written out or read from a setting built on `Text`.
- **`port:`** is 587 when you leave it out: the submission port, which Cloudflare Workers allows.
- **`credential:`** gives the username and the password, each read from a
  setting, the password from a secret one.

A mistake in any of them is `connection.key_invalid`, `connection.key_missing`
or `connection.value_invalid` ([Connecting in
`app.jadpo`](11-integrations.md#connecting-in-appjadpo)).

### TLS

**To another machine** the driver always uses TLS. It upgrades the connection
with `STARTTLS`, or speaks TLS from the start on port 465, and checks the
server's certificate and name. A server that offers no TLS, or whose
certificate fails the check, makes the send `misconfigured`, so a credential
never goes in the clear.

**To this machine** (`localhost`, `127.0.0.1`, `::1`) it doesn't use
`STARTTLS`, whether the server offers it or not, as for a database there
([PostgreSQL over TLS](05-data.md#postgresql-over-tls)). A stock Postfix offers
it with a self-signed certificate that no check passes.

### The message it writes

Lines end in CRLF and every part is in base64. The text and the HTML go
as `multipart/alternative`, with attachments beside them in
`multipart/mixed`. A subject that isn't plain ASCII is written as RFC
2047 encoded words, and `Date:` comes from the host's clock. The server
adds the `Message-ID:`, as RFC 6409 says a submission server does.

### When a send goes wrong

| What happened | Result |
|---|---|
| The server can't be reached, refuses for now (`4xx`), or drops the connection before the end of the message went out | It surely took nothing, so the delivery is retried |
| No answer once the end of the message went out | The message may have been taken, and SMTP takes no idempotency key, so the delivery is parked as `outcome_unknown` |
| A recipient refused for good (`5xx`) | Fails as `recipient_rejected` |
| A refused message | Fails as `message_rejected` |
| A refused credential or sender | `misconfigured` |

Every driver classifies its calls this way ([How every outside call is made
safe](#how-every-outside-call-is-made-safe)).

## Bulk mail
<!-- topic: bulk-mail -->

Bulk mail is the same news sent to many people: a newsletter, an announcement,
a product update. The rest of an app's mail is transactional: it tells one
person about their own account, order or request, and they need it whether or
not they want newsletters. Mail providers treat the two apart, and so does
Jadpo:

- **Its type.** A bulk email is `type X = BulkEmailMessage { ... }`. Its
  folder, templates, subject and `emit` work as any [email](#email)'s do.
- **Its connection.** It goes through one of its own, which `email: { bulk: }`
  names, so complaints about a newsletter never hold up a sign-in link.
- **Its unsubscribe.** It carries a one-click unsubscribe, and it isn't sent to
  an address that used one.

Jadpo's own emails, the sign-in and privacy emails, are always
transactional, and so is your own version of one
([Built-in emails](#built-in-emails), level 4).

### Sending a newsletter

Here members of a notes app say whether they want the monthly news, and an
action sends it to each one who does.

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
Here it is `wants_news`, a field on the member, and the query picks only the
members who have it set.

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

`app.jadpo` names a second connection for bulk mail:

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

| Line | What it does |
|---|---|
| `news: {` | A second mail server, for bulk mail only. |
| `bulk: {` | Says how bulk mail is sent. |
| `connection: news` | Sends it through that server. |
| `from: config.news_sender` | Who it is from. |
| `signing_key: config.unsubscribe_key` | Signs the unsubscribe links. |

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

Both connections can be to one provider. For Postmark they are two connections
to the same package, each with its own message stream, since Postmark keeps
transactional and broadcast mail on separate streams.

### The unsubscribe

Every bulk email carries a one-click unsubscribe, as Gmail and Yahoo ask of
bulk senders, written as RFC 8058 says:

```text
List-Unsubscribe: <https://notes.example/email/unsubscribe?token=…>
List-Unsubscribe-Post: List-Unsubscribe=One-Click
```

- **An unsubscribe is honoured as each email is sent.** One unsubscribe stops
  all of the app's bulk mail to that address, and none of its transactional
  mail. A bulk email to that address is sent to nobody, and its delivery is
  done.
- **The mail reader's button** posts to `POST /email/unsubscribe`, which the
  runtime answers itself, in the first API that accepts browser sessions. It
  needs no cookie and no sign-in, since the reader's provider posts it from its
  own servers. It answers `204` however often it is asked, and `404` with
  `unsubscribe_link_invalid` for a token the app didn't send.
- **The visible link**, `{{ unsubscribe_link }}`, opens your frontend's page at
  the same origin, `bulk: { link: }`, with `?token=`. The page posts the token
  to `POST /email/unsubscribe`, in its query or as `{ "token": "…" }`. Loading
  the page unsubscribes nothing, so a mail scanner that follows links changes
  nothing.
- **The token** names the address by a digest of it, never the address itself,
  with a signature made with `signing_key:`, so a link can't be made for
  someone else's address. It never expires.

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

Jadpo doesn't decide who may be sent bulk mail. Whether a person consented, or
is a customer you may write to under a soft opt-in, is your app's data. You
honour it in the query that picks the readers.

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

A newsletter declared as `EmailMessage` would go out without an unsubscribe.
The compiler can't tell what an email means, but it can see one sent the way
bulk mail is: emitted for each item of a `for` loop, or by the action a batch's
`each:` calls, with every field but `to:` and `locale:` the same for every
item. That is [`email.sent_in_bulk`](../errors/email.sent_in_bulk.md).

You can decline it with a reason, since a notice can rightly tell everyone the
same thing, such as a service outage. A reminder that names each person's own
book, or an invoice with their own total, is never reported.

## Built-in emails
<!-- topic: built-in-emails -->

Jadpo sends some emails itself: the magic-link email ([Magic
links](08-identity.md#magic-links)) and the privacy emails ([Data
requests](15-personal-data.md#data-requests)). They work with nothing written.
To change them, go as far as you need, and each level keeps the ones below it:

| Level | You change |
|---|---|
| [1](#level-1-nothing) | Nothing |
| [2](#level-2-change-the-words) | The words |
| [3](#level-3-branding) | The layout around every email |
| [4](#level-4-your-own-email) | The whole email, which Jadpo still sends |
| [5](#level-5-your-own-sending) | How it is sent |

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

Jadpo renders its own email, HTML and text, in the person's language, with
Jadpo's wording ([Jadpo's own magic-link email](#jadpos-own-magic-link-email)).
The wording comes in `en_gb` and `en_us`, and releases add locales.

If your app supports another locale, you supply the wording (level 2). Until
you do, `jadpo check` fails with one error listing every Jadpo message the
locale is missing, unless the locale is `in_progress:`, which falls back as any
translation does ([Languages](10-configuration-and-time.md#languages)).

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

- **`{app_name}`** is the application's `display_name:` ([The application's
  name](#the-applications-name)), and any Jadpo message may use it. To
  translate the name, reword the messages.
- **Which messages.** Only those of features your app has switched on.
  Magic-link wording without `magic_link:` is an error saying the feature is
  off. `jadpo translations builtin` lists the messages your app has on, with
  their fields.
- **Where they show.** In emails and failures only, since Jadpo shows no pages.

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

These messages are on once you declare `magic_link:`. Then they are listed,
required in your app's other locales and rewordable.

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

Every email, built in or your app's own, is wrapped in your app's shared email
layout. So built-in emails carry your branding with no other change. The layout
is optional, and an app has at most one, in `shared/emails/layout.html` and
`shared/emails/layout.txt`. Without it, Jadpo's plain layout is used.

The layout is checked under the same strict rules as
[templates](#what-a-template-may-not-do), may call translations, and receives:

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

`{{ content }}` is where each email goes: its `.html` in `layout.html` and its
`.txt` in `layout.txt`. You can keep either file without the other. `{{
app.display_name }}` without a `display_name:` is `email.settings_invalid`.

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

The messages it calls, such as `SignInHeading` and `SignInCodeLine`, are the
domain's own `Message` types, one to a file in `translations/`. The rest is as
for any of your app's emails: a `.txt` template beside the `.html`, the
[template rules](#what-a-template-may-not-do) and the shared layout. Your app's
code never emits `MagicLinkEmail`. [Your own magic-link
email](#your-own-magic-link-email) says how Jadpo fills and sends it.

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
  and a provider that replays a key's first answer still sends the link
  that works.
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
invoice, as HTML or PDF. It works as an [email](#email) does: a type for the
values it uses, and a template beside it, in the domain's `documents/` folder.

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

`documents.html(…, locale: Locale.en_gb)` renders the invoice in that language,
and gives the HTML as `Text`. The test shows the layout around the template,
the translated heading, and the customer's name escaped.

- **Where you may call it.** Wherever a translation may be called, for previews
  and in tests. It is pure.
- **What a template may do.** It follows the strict [template
  rules](#what-a-template-may-not-do). It reads the document's fields and
  `locale`, the locale it is rendered in, and writes translations and
  `text.format` in it without a `locale:`. It may include an email partial
  ([Partials](#partials-pieces-several-emails-share)).
- **Escaping.** What it writes out is escaped as an email's HTML is
  ([What is written out](#what-is-written-out)): `&`, `<`, `>`, `"` and
  `'` become character references, a translation's placeholders
  included. Markup goes in only as an `Html` value, which holds only what
  the sanitiser keeps ([Text formats](19-standard-library.md#text-formats)).
- **The layout** is `shared/documents/layout.html` if it exists, and otherwise
  nothing is put around the template's own HTML. It reads `content`, the
  document's HTML, written as it is, and `locale`. `documents: { layout:
  "shared/documents/letterhead.html" }` names another file in
  `shared/documents/`.

| Mistake | Error |
|---|---|
| A document with no template, a template beside no document, or a file in `shared/documents/` that isn't the layout | `email.template_missing` |
| A field the template never writes | `email.field_unused`, which you can decline |
| A template that does more than read, translate and format | `template.not_allowed` |
| A `documents:` that holds anything else, or names a layout that isn't there | `documents.settings_invalid` |

### PDFs

`documents.pdf(document, locale:)` renders the same HTML and gives it as a PDF.
A provider turns the HTML into the PDF, through a package that provides
`documents` ([How a package provides a
capability](11-integrations.md#how-a-package-provides-a-capability)). Here that
is a hosted API, Acme PDF.

Rendering is heavy work, so a subscriber does it, never a route: issuing an
invoice emits an event, and its subscriber renders the invoice and keeps the
PDF.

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

| Line | What it does |
|---|---|
| `attempt documents.pdf(` | Renders the invoice through the connection `documents:` names. |
| `timed_out: InvoiceNotRendered` | Says which failure a render that takes too long gives, so the delivery tries again. |
| `attempt invoices.put(pdf, FileType.pdf)` | Keeps the PDF in the `invoices` store. |
| `pdf: file` | Puts the file on the invoice. |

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

- **When to call it.** `documents.pdf` gives the PDF's `Bytes`. It is an
  outside call, so it is made outside a transaction, as `put` is ([Outside
  calls hold no
  transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)).
- **Never from a route.** A `documents.pdf` call a route's action reaches,
  itself or through what it calls, is
  [`documents.pdf_in_route`](../errors/documents.pdf_in_route.md), which names
  the subscriber shape.
- **The connection** needs no `domains:`, since only `documents.pdf` calls it.
  A `documents.pdf` with no `documents: { connection: }`, and a `connection:`
  naming one that doesn't provide `documents`, are
  `documents.settings_invalid`.
- **When it fails.** A render that takes longer than the connection's
  `timeout:` on every attempt ends in `timed_out`, which its `attempt` maps to
  one of your `unavailable` failures. A provider that can't be reached is the
  runtime's `unavailable`. Either way the subscriber's delivery tries again.
- **How many at once.** No more than the provider's `max_concurrent:` allows
  ([How polls and `max_concurrent:` run](11-integrations.md#how-polls-and-max_concurrent-run)).
- **In tests and `jadpo dev`** every render gives a placeholder PDF, the same
  bytes each time, and the provider is asked nothing. The exception is a
  service `jadpo dev` runs, such as Gotenberg, which does render unless
  `--fake` names its connection. A test renders through an action, never
  calling `documents.pdf` itself, and reads the HTML with `documents.html`
  ([Provider calls and capabilities in
  tests](13-testing.md#provider-calls-and-capabilities-in-tests)).
- **Proving a package.** `jadpo package conform <package> documents` proves a package renders
  ([Proving a package works](11-integrations.md#proving-a-package-works)).

**Rendering without a hosted service.** Gotenberg's package runs it as a
service that `jadpo dev` starts beside the app ([Running a service in a
container](11-integrations.md#running-a-service-in-a-container)). The
connection is `pdfs: { package: Gotenberg.v9  paper: "A4" }` in place of Acme
PDF's, and nothing else in the app changes.

A provider may answer with the PDF itself rather than JSON holding its bytes,
as Gotenberg does. Its operation's `output:` is then `Bytes`, read whole, and
its mapping reads `pdf: response` ([An answer read
whole](11-integrations.md#an-answer-read-whole)).

## Search
<!-- topic: search -->

[Add search to a list](../guides/15-add-search-to-a-list.md) does the whole job, start to finish.

Give an entity a `search:` section and people can search its records by words.
Jadpo makes the index and keeps it up to date. The search runs in your
PostgreSQL database, so you need nothing else.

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

- `fields: [title, notes]` says which fields are searched, the most important first.
- `language: SearchLanguage.english` says which language they are in.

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

`where: Todo matches phrase` finds the todos that hold the words. `SearchText`
is a built-in type for what people type into search boxes.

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

- **The fields.** `fields:` lists text fields of the entity (a type built on
  `Text`, kept in one text column), by name. The first field's words weigh most
  when ordering results, then the second's and the third's. The fourth and
  every field after it weigh least. A field that is `none` has no words.
- **The language.** It reduces each word to its stem, and leaves out its stop
  words, such as "the". You always write it: there is no default. `simple`
  stems nothing and leaves nothing out. The others are PostgreSQL 16's:
  `arabic`, `armenian`, `basque`, `catalan`, `danish`, `dutch`, `english`,
  `finnish`, `french`, `german`, `greek`, `hindi`, `hungarian`, `indonesian`,
  `irish`, `italian`, `lithuanian`, `nepali`, `norwegian`, `portuguese`,
  `romanian`, `russian`, `serbian`, `spanish`, `swedish`, `tamil`, `turkish`
  and `yiddish`.
- **The phrase.** A `SearchText` ([Values and types](02-values-and-types.md))
  is 1 to 200 characters with no line breaks, tabs or other control characters.
  It is read as words, quoted phrases and `-word`: `pack "the van" -books`
  finds records with "pack" and the phrase "the van" but not "books". Every
  word must match. An `or` someone types is a word like any other, and a stop
  word in most languages. A phrase of only stop words, or of no words, finds
  nothing.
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

To give a long list a page at a time, return a `Page<TodoView>` and say where each page starts.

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

- `Page<TodoView>` replaces the list, and `page:` replaces `limit:`.
- `size:` is how many records a page holds, here 2 unless the caller asks for another number.
- `after:` is the cursor the last page gave as its `next`. Leave it out for the first page.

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

You don't need this to use search. PostgreSQL keeps the words in a column of
the entity's table, `jadpo_search`, which it works out from the fields on every
write, so they can never disagree with the record. A GIN index finds the
records that match. `jadpo migrate new` writes both. The migration for the
todos above holds:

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

Here each member reads only their own notes. `read: [owner_id]` in the entity's
policy says so, and the query says nothing about it:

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

Bob's note uses the word three times, but Ann's search never finds it, and her
two notes come one to a page as if Bob's weren't there.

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

PostgreSQL's search does most apps. To use an engine instead, such as
Meilisearch, Typesense, Algolia or OpenSearch, add `store:`, naming a
connection whose package provides `search` ([How a package provides a
capability](11-integrations.md#how-a-package-provides-a-capability)). Your
queries stay as they are:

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

- **What the engine holds.** Each record is one document, kept under its `id`,
  which must be a `Uuid`. It holds each field `fields:` lists, by its name,
  and, for a record that belongs to a tenant, its tenancy reference
  ([Tenancy](09-policy.md#tenancy)). One connection is one index, so it keeps
  one entity's records. Anything wrong with `store:` is
  `search.settings_invalid`.
- **Only equality filters reach an engine.** A `matches` query may only have
  `where:` and `where_present:` lines that test `==` on what a document holds,
  against a parameter or text, and gives its records best first, with no
  `order:`. Anything else is `query.condition_unsupported` naming PostgreSQL
  search, which can filter any way. A filter whose `where_present:` value is
  `none` is left out.
- **Policy still applies.** The engine returns ranked ids, and Jadpo reads
  those records through the query, with policy, the lifecycle's `visible:` and
  every line applied as for any query ([Policy](09-policy.md)). So a result is
  never one the caller couldn't read. When policy hides some, the engine is
  asked for more until the page is full or the engine has no more, up to its
  1,000 best. A page's cursor says how many of the engine's best it has passed,
  so a record the caller can't see never moves one they can.
- **When the engine fails.** One that can't be reached, or refuses, makes the search `unavailable`.
- **Kept up to date after commit.** Every committed change to a document's
  fields reaches the engine through the outbox, the record's create and delete
  included, a cascade's and a purge's too. It is retried like any delivery
  ([Delivery: at least once, safe to
  repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)). Each
  delivery reads the record as it is then, and once the engine has answered
  reads it again, sending or removing it again if it changed meanwhile. So the
  engine never keeps a document its record no longer has. Erasing a person
  removes their records from the index
  ([Erasure](15-personal-data.md#erasure)), as their deletion does.
- **Rebuilding the index.** `jadpo search reindex <Entity>` sends every
  record's document again, as the outbox does, from the entity's records
  ([`jadpo search reindex`](14-tooling.md#jadpo-search-reindex)), so an
  index that was emptied, is new, or fell out of step answers every
  search as the records say. A record erased before is gone, so it is
  never sent, and nothing but the document's fields is.
- **Engine features** (synonyms, ranking rules, typo tolerance settings,
  which fields can be filtered) are the package's own operations, called
  from a domain the connection lists.
- **Development and tests use PostgreSQL search** whatever production uses, so
  nothing leaves the machine and no engine is needed to run a test. That is why
  `language:` is still written, and why every database keeps the words' column
  and its index. Each search gives PostgreSQL's ranked ids of the same records,
  filtered the same way, read back through the query as an engine's are.

## Bot protection
<!-- topic: bot-protection -->

Bot protection stops scripts from using a public form, such as a sign-up or a
demo request. The browser shows a challenge widget from a provider, such as
Cloudflare Turnstile, hCaptcha or reCAPTCHA. The widget gives a token, and your
app asks the provider whether the token passes. You name the provider's
connection once, and a route asks for the check with `bot_check: true`.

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

- `shield: { package: AcmeShield.v1 … }` connects the provider, with its key,
  its address and the site key its widget shows.
- `bot_check: { connection: shield }` checks tokens through it.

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

`bot_check: true` is the only line the check adds to the route.

With an installed package, that is everything. Here the app describes Acme
Shield itself, in `shared/providers/acme_shield/v1/`: the provider's one
operation, and how the check maps onto it ([How a package checks a
token](#how-a-package-checks-a-token)). `package.jadpo` and `provider.jadpo`:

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

- **What the frontend does.** It shows the widget and sends the token in the
  `X-Bot-Check` header, never in the route's input. A token is used once, so it
  resets the widget after each request. The route's OpenAPI operation lists the
  header and the failure.
- **When it is checked.** Once the caller is known and before the input is read
  or anything runs, within the request's deadline.
- **A failed check** is the built-in failure `bot_check_failed` (403), worded
  from translations like every failure ([Failures for client
  apps](10-configuration-and-time.md#failures-for-client-apps)). A request with
  no token, or one longer than 2,048 characters, fails without a call.
- **An unreachable provider refuses the request,** `unavailable` (503). To let
  requests through while it is down, write `pass_when_unreachable: true` in
  `bot_check:`. That needs an
  [acceptance](18-records-and-manifest.md#acceptances),
  `PolicyChange.bot_check_loosened`, listed in the approval report. An answer
  that can't be read, or a connection whose settings are refused, is never a
  pass.
- **Jadpo's own public endpoints are checked too,** the magic-link and data
  requests, whenever `bot_check:` names a connection. No other generated route
  takes the check.
- **A score,** as reCAPTCHA gives, is compared with a threshold the connection
  sets, and a request scoring under it fails.
- **Development and tests pass every check** through a local driver, and a test
  can script `bot_check_failed` ([Fakes for
  integrations](13-testing.md#fakes-for-integrations)).
- `bot_check: true` with no `bot_check:` connection is
  [`bot_check.settings_invalid`](../errors/bot_check.settings_invalid.md),
  naming the setting to add.

### How a package checks a token

You need this only to write a package. It maps the check onto one of its
operations in `provides/bot_check.jadpo`, as data, the way [a package provides
any capability](11-integrations.md#how-a-package-provides-a-capability), as
Acme Shield's does above:

- **`input:`** gives each of the operation's fields one of:
  - `check.token`, the widget's token;
  - `check.client_address`, the address the request counts as ([Client
    addresses](10-configuration-and-time.md#client-addresses)). It may be
    unknown, so only a field the provider can go without takes it;
  - `settings.<name>`, a setting the package declares;
  - a value written there.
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

Outgoing webhooks tell your customers' systems when something happens in your
app. A customer registers an address, and the public events you choose are
posted to it, typed from the event, signed and retried.

To post events to one address of your own choosing instead, use a connection
with `driver: Driver.webhook` ([Publishing events
outward](12-jobs-and-events.md#publishing-events-outward)). To receive a
webhook, see [Receive a webhook](../guides/17-receive-a-webhook.md).

Customers' addresses can't be listed as connections, so outgoing webhooks get
one network exception, owned by the runtime and listed once in the network
report ([The network report](11-integrations.md#the-network-report)). Nothing
else in your app, a package included, can reach an address that isn't a
declared connection. The exception's guards are fixed:

- HTTPS only;
- no private, loopback or link-local addresses, checked on the resolved
  address at every attempt;
- no redirects followed.

### Addresses customers register

Say which events a customer can receive in `webhooks:`, on the customer's
entity. In this market, each stall hears of the orders placed with it, and each
trader hears of their own payouts:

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

`webhooks: { events: [OrderPlaced] }` lets each stall register addresses, and sends them its orders.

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

- `public type` makes the event part of what your customers rely on.
- `wire_name: "order.placed"` is the name they see.
- `stall_id: Stall.id` says whose addresses receive it.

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

`Stall.register_webhook(input.stall_id, input.address)` keeps the address and
gives its secret. Jadpo generates that operation, and ones to list and remove
addresses.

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

**Which events**

- Each one `webhooks:` lists is a `public` event of one of your domains,
  holding no `File` or `FileContents`. It is named outside by its `wire_name:`
  or its domain and name, no two alike.
- It has exactly one field typed `<Entity>.id`, which names the record whose
  addresses receive it, so an event never reaches another customer's address.
  An event with no such field, with two, or with one that may be `none`, is
  [`publishing.invalid`](../errors/publishing.invalid.md).
- An event two entities both list, naming a record of each in a field of its
  own, goes to both records' addresses.

**The operations**

| Operation | What it does | Needs |
|---|---|---|
| `Stall.register_webhook(stall_id, url)` | Keeps the address, in the action's transaction, and gives its secret, a `WebhookSecret` | The record's `update` grant, `not_permitted` otherwise |
| `Stall.webhooks(stall_id)` | Lists the record's addresses, oldest first, as `RegisteredWebhook`s with `id`, `url` and `registered_at`, never the secret | The record's `read` grant; for any other caller, the list is empty |
| `Stall.remove_webhook(webhook_id)` | Deletes one. An `id` no address has, or another entity's, removes nothing | The record's `update` grant |

Only an action calls them (`type.auth_sessions_context`). Jadpo keeps the
addresses as it keeps a service's keys ([Service
credentials](08-identity.md#service-credentials)).

- **The secret is shown once.** It is a Standard Webhooks secret: `whsec_` and
  the Base64 of 32 random bytes, text an `Output` can send. The response that
  carries it is never kept for an idempotent repeat, and a `WebhookSecret`
  can't be stored in an entity (`type.auth_credential_stored`).
- **Changing a secret.** The customer registers the address again, and removes
  the old one once its receiver has the new secret. Until then the address is
  sent each event twice, each signed with its own secret, under the same id.
- **An address that can't be used** is the built-in `webhook_address_invalid`
  (`invalid_value`, 422). It must be HTTPS to a public host. Refused are
  `localhost`, an IPv4 or IPv6 address that isn't public or is written other
  than in its usual form (`127.1`), a user name or password, a fragment, and
  more than 2,048 bytes.
- **Too many.** A record has at most ten addresses, and an eleventh is
  `webhook_addresses_full` (`conflict`, 409). Both failures pass through an
  action without being listed in its `fails`, as sign-in's do.

**Sending**

- **What is sent.** What a `Driver.webhook` connection sends ([Publishing
  events outward](12-jobs-and-events.md#publishing-events-outward)): a `POST`
  of `{"id": "…", "type": "order.placed", "data": {…}}`. It is signed as
  Standard Webhooks signs, with `webhook-id` the event's id,
  `webhook-timestamp` the time it is sent and `webhook-signature` under the
  address's own secret. It carries no `traceparent` ([Jadpo's own calls to the
  apps it trusts](#jadpos-own-calls-to-the-apps-it-trusts)). A Jadpo app
  receives it with `SignatureScheme.standard_webhooks` and the secret it was
  given.
- **Retries.** Each event is posted to each of the record's addresses at least
  once, tried as a subscriber's is: 10 attempts within 24 hours. An address
  that answers `2xx` has it, and a retry posts only to the others, under the
  same id. So one address that can't take an event never stops the others
  getting it.

  | An address's answer | Result |
  |---|---|
  | `408`, `429`, `5xx` or none | Tried again |
  | A redirect, `401`, `403`, or an address the guards refuse | `misconfigured` |
  | Any other refusal | `refused` |

  When no address is worth another try, the delivery ends as the first refusal
  says, waiting in `jadpo deliveries` for an operator. A record that is gone,
  or has no addresses, is sent nothing.
- **The guards, at every attempt.** Each attempt looks the address's host up
  again and connects only to a public address it gives. So a name that has come
  to resolve somewhere private is refused before anything is sent. The
  connection's certificate is checked, and a redirect is an answer, never
  followed. On Workers the address is checked as written, and the platform's
  strictly public `fetch`, which the generated Wrangler file turns on, does the
  rest.
- **The secret is kept sealed** with the application's `field_encryption_key:`
  ([Encrypted fields](15-personal-data.md#encrypted-fields)), in the
  `jadpo_webhook_addresses` system table of the entity's store. An app with
  `webhooks:` names a key, or it is
  [`data.field_encryption_key_required`](../errors/data.field_encryption_key_required.md).
  The key's re-seal moves the secrets to a new key with the sealed fields, and
  `jadpo config rotation` counts them as `Stall.webhooks`. A secret is never
  logged, listed or handed to the call that sends.
- **What needs accepting.** Adding `webhooks:` to an entity needs
  `outgoing_webhooks: NetworkChange.host_added`
  ([Acceptances](18-records-and-manifest.md#acceptances)), since the network
  report lists the exception as `outgoing_webhooks` for each such entity, kept
  in `network.jadpo_record`. Personal data in an event can't be erased once it
  has been sent, so the [personal-data report](15-personal-data.md) lists it
  there and it needs an `ErasureNotPossible` acceptance.
- **Names.** Each API's OpenAPI document lists the events in `x-jadpo-events`.
  No connection may be called `outgoing_webhooks`.
- **In development and tests nothing leaves.** `jadpo dev` logs each
  event in place of sending it, `… publish order.placed ✓ logged to
  outgoing_webhooks`, and a test's host catches it.

## Analytics
<!-- topic: analytics -->

Jadpo can count what people do in your app and what the app answers: how far
they get in each journey, what they are refused and how often, and what is slow.
Turn it on with one line, which `jadpo new` writes for a new app:

```jadpo check project=analytics file=app.jadpo
application {
    analytics: true
}
```

An app without the line records nothing, so taking a new version of Jadpo never
starts it. There are no events to name: Jadpo already knows every route, journey
and way to refuse. Read it with
[`jadpo analytics`](14-tooling.md#jadpo-analytics).

It is kept in the app's own database, PostgreSQL or D1, and sent to nobody else.
An app with no database keeps none. Adding the line adds four tables, so an app
with a database needs a migration with it: `jadpo migrate new analytics`.

### What is recorded

| What | When |
|---|---|
| A route | Each time it is called, on its own or for a page |
| A page | Each time someone opens it, with the stage it was at |
| A step | Each step of a [form](22-pages.md) someone reaches, checking their answers, and finishing |
| A press | Each button pressed on a page |
| A version | Each request that is given a version of an [experiment](#trying-versions-on-visitors) |
| A goal | Each time a route runs the goal of an experiment that is running, and it works |

Each has when it happened, whether it worked or which refusal it met, how long it
took, the release that answered, the [flags](#feature-flags) that were read, the
kind of client (`phone`, `tablet`, `computer`, `program` or `crawler`) and
whether someone was signed in. A route has the names of the fields that were
filled in.

**What someone sent is never recorded:** no name, contact detail, choice or
amount, and nothing they typed. Nor is a record's id, a person's id, an address
on the network, the browser's own description of itself or a whole web address.
A route is `GET /orders/{order_id}`, and never which order. A request for
something the app doesn't have isn't recorded at all.

### Visits

What one browser does in one day is a visit, and reads as one list in order. The
server records each step as it draws it, so a visit is the same with and without
JavaScript, and nothing is stored on the visitor's device for it.

A visit is known by a code made from the address, the browser and a random key.
The key is replaced each day and the old one deleted, so one day's visits can't
be joined to the next day's, by you or by Jadpo. The address is used to make the
code, and isn't kept.

A browser that sends Global Privacy Control or Do Not Track is counted without a
code, so nothing it does is joined together. So is a crawler, and a program.

Whether you must ask people first depends on where they are and what you do with
the numbers. Jadpo doesn't answer that for you.

### How long it is kept

| What | Kept |
|---|---|
| Each thing that happened | Until the end of the next day |
| Totals by the hour | 90 days |
| Totals by the day | 3 years |

The app's own [tick](12-jobs-and-events.md#the-tick) clears them, once an hour,
and `jadpo analytics --json` says when it last did.

An app holds about a million events at most. Past its part of that, a day keeps
a share of its visits, each whole, and `jadpo analytics` says so. Totals still
count everything, apart from visits, which are then an estimate.

### When the database is slow or down

The app answers first and records afterwards, a second's requests at a time, so
nobody waits for it. What can't be written waits in memory, up to 2,000 events.
Past that they are dropped, and how many is counted and shown.

### When something really changed

Once an hour Jadpo holds up to 50 main numbers against the same hours of earlier
weeks: how often each route, step and button is used, and how often a route
refuses and is slow. A number has changed only when it is far from what every
one of those weeks had, two hours running. Nothing is said until there are four
weeks to compare.

A change is one `analytics.changed` line in the log, and is shown by `jadpo
analytics`. It is sent nowhere. The line gives what was counted and what was
expected, with the refusal behind it, and the release or the kind of client when
one is:

```json
{"event":"analytics.changed","what":"refused","kind":"route","name":"POST /orders","count":41,"expected":3,"happened":160,"code":"card_declined","release":"4f2a90c1d7e3"}
```

A change that lasts is said once a day.

### Settings of a deployment

| Variable | What it does |
|---|---|
| `JADPO_ANALYTICS=false` | Records nothing, without a new release |
| `JADPO_ANALYTICS_EVENT_DAYS` | How many days after its own each thing that happened is kept: 1 unless you say, at most 30 |

## Trying versions on visitors
<!-- topic: experiments -->

An experiment, or A/B test, shows visitors different versions of something and
counts which one gets more of them to a goal. Here a shop tries a page in one
column, to see whether more people order. It works on a site with a few hundred
visitors a month, as well as on a busy one.

It is a [flag](#feature-flags) with a goal, in an app that keeps
[analytics](#analytics):

```jadpo fragment
use ordering
use ordering/types { CheckoutLayout }

flags {
    /// How the checkout is laid out, while we see which one sells.
    checkout_layout: CheckoutLayout {
        default: CheckoutLayout.classic
        owner: "payments"
        expires: "2099-12-15"
        experiment: {
            goal: ordering.place_order
        }
    }
}
```

The goal is an action that a route runs. A visitor reaches it when that route
works for them, from a page or an app of your own.

```text
jadpo experiments start checkout_layout
jadpo experiments
jadpo experiments stop checkout_layout single_column
```

- The first gives each version an even share of visitors.
- The second says how it stands, and what to do once it knows
  ([`jadpo experiments`](14-tooling.md#jadpo-experiments)).
- The third ends it and gives everyone the version you name, or with none the
  one they had before.

Until you start it, everyone gets the flag's value. **It never switches by
itself.** When it ends it says so once in the log, as `experiment.ended`, and
you decide.

### Who sees which version

A visitor keeps one version for the day, signed in or not, chosen by their
[visit's code](#visits). Nothing is stored on their device for it. That has a
price:

- **Another day may show another version**, since a visit's code changes each
  day.
- **A goal counts only on the same day**, so someone who looks today and orders
  on Friday isn't counted as an order. For something people think over for
  days, choose an earlier goal, such as adding to the basket.
- **A phone that moves from Wi-Fi to its own network** is a new visit, and may
  see the other version.

A crawler, a program and a browser that asks not to be followed get everyone's
value, and aren't counted.

### When it answers

It counts whole days, from the day after you start it, and looks at the numbers
three times:

| Look | It ends if a version is this likely to be better |
|---|---|
| After 2 weeks | 95% |
| After 4 weeks | 90% |
| After 8 weeks | 80%, and otherwise it says to keep what you had |

It ends early, too, when every other version is as likely to be worse. Between
looks it says only that it is too early: a number watched every day looks good
on some day, whatever it counts.

**80% likely isn't proof.** Waiting for proof on a quiet site takes years, and
most of what a better version would have earned is lost meanwhile. In a
simulation with 1,000 visitors a month and big differences between versions, 7 in
100 of the switches it advised were to a worse version. When versions differed
only a little it was 22 in 100. So on a quiet site try bold changes, such as a
new layout or a shorter form, and not the colour of a button.

With as many visitors and two versions that are really the same, it still advised a
switch one time in seven, which costs nothing but the switch.

Past what an app's analytics hold, visits are an estimate
([How long it is kept](#how-long-it-is-kept)), and an experiment is that much
less sure.

## What isn't built in
<!-- topic: not-built-in -->

Some features other frameworks offer aren't part of Jadpo, because the compiler
gains little by knowing about them. This is what to do instead:

| Feature | Why not, or not yet |
|---|---|
| Live queries | Not in Jadpo. A live stream of every change to a query's results would have to apply policy again to every change, for every subscriber, as of that change. Push the change yourself instead: the action that makes it sends a message to a [channel](12-jobs-and-events.md#channels), held to what every subscriber may read, such as "project 7 changed", and the client reads what changed through a route, sending the revision header so a cache doesn't hide its own writes ([Write revisions](07-http.md#write-revisions)) |
| Generated admin screens | Not in Jadpo. A screen that may change any record is the hole policy exists to close. Staff use routes their roles grant, from the app's own frontend, and operators use `jadpo` commands ([The `jadpo` command](14-tooling.md#the-jadpo-command)) |
| Payments | Money moves at the provider, so an integration plus [webhooks](07-http.md#webhooks) ([External services](11-integrations.md)) is the right shape, and the compiler gains nothing more |
| Content management | Content is application data |
| Quotas and plan limits | A plan's limits are application data, checked by an action; counting uses [counters](06-reads-and-writes.md#counters-and-other-one-step-updates) or a [total the runtime keeps](05-data.md#totals-the-runtime-keeps), whose bound holds a fixed limit however many requests race |
| Background job dashboards | Already the operator commands ([Commands for background work](14-tooling.md#commands-for-background-work)) |

### Why each service is built in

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
| Analytics | Yes | Jadpo knows every route, journey and way to refuse, so there are no events to name, and it can hold back what someone sent | `analytics: true` in `application { }`; tables in the app's own database |
| Outgoing webhooks | Yes | Payloads typed from events; signing and retries generated; one guarded network exception | `publishing:` in `application { }`, through a `Driver.webhook` connection; the addresses customers register, `webhooks:` on the customer's entity |
| Field encryption | Yes | Encrypted fields kept out of logs, indexes and filters | [Encrypted fields](15-personal-data.md#encrypted-fields) |
| Realtime messages | Yes, as part of HTTP | Sign-in and policy are checked when a socket opens and for each message; a channel's messages hold only what every subscriber may read | `WEBSOCKET` routes ([WebSockets](07-http.md#websockets)) and channels in a domain's `channels/` ([Channels](12-jobs-and-events.md#channels)) |
| Matter devices | Yes, through `Driver.matter`, natively | A device's attributes are typed as the app's own values; every command passes policy and is logged; each device's certificates are checked before it joins; no hub or other program between the app and its devices | A `Driver.matter` connection in `app.jadpo` with a `Matter.Fabric` setting; devices in the events store ([Matter devices](11-integrations.md#matter-devices)) |
| Admin screens, payments, CMS, analytics, quotas, media transformations | No, or later | The compiler gains little, or the feature is not a backend's | Not built in; media services (Cloudinary, Uploadcare) are ordinary packages |

## Rate limits on Workers
<!-- topic: rate-limits-on-workers -->

A Worker's instances share no memory, so on Cloudflare Workers your [rate
limits](#rate-limits) need a store that every instance can reach. There are
two:

| | Cloudflare's binding | Redis |
|---|---|---|
| Holds a limit | Roughly | In one count across every location |
| Windows | 10 or 60 seconds | Any, from a second to a day |
| Costs | Nothing to run | A Redis service, and a connection for each request |

### Choosing the store

`rate_limits: { store: }` in `application { }` names one connection, with
`Driver.redis` or `Driver.cloudflare_rate_limits`, and nothing else
(`rate_limits.store_invalid`).

A deployable built for Workers that serves an API needs a store
(`rate_limits.store_required`). One that serves no API has no routes to limit.

### Cloudflare's binding: `Driver.cloudflare_rate_limits`

`Driver.cloudflare_rate_limits` runs only on Workers, so a native
deployable that serves an API with that store is refused
(`deployable.target_unsupported`), naming Redis. Its `namespace:` is a
whole number of at least 1.

- **One binding for each limit.** A binding counts one limit over one window.
  It is named for the connection and the limit, such as `LIMITS_120_PER_60S`,
  and numbered from `namespace:` in order of window and then of requests.
  `jadpo build` writes each into the Wrangler file as `ratelimits: [{ name,
  namespace_id, simple: { limit, period } }]`. Adding a limit can renumber the
  ones after it, which loses at most a window's counts.
- **Windows** of 10 and 60 seconds. The default limits are a minute's (600 for
  a signed-in caller, 120 for an address). A route or an API that writes any
  other window is refused where it wrote it (`rate_limits.window_unsupported`).
- **Several deployables.** A limit has the same namespace in every deployable,
  and a deployable's Wrangler file names only those its own routes count.
- **`Retry-After`** is the window's whole length, since the binding doesn't say
  when its window ends.

### What the binding promises

Treat a limit in this binding as rough. It refuses a client that keeps on
asking, but well past the number you wrote. Use it to shed abuse, not to
enforce a total ([What a limit doesn't promise](#what-a-limit-doesnt-promise)).
Here is what it did, measured once, from one location (London, LHR), on
2026-11-04, with one client and no other traffic on the account:

| Limit | What happened |
|---|---|
| 5 in 10 seconds, one request after another | 24 passed before the first 429 |
| 10 in 60 seconds, one after another | 49 passed before the first 429 |
| 120 in 60 seconds, one after another | 200 passed with none refused, when the check stopped |
| 5 in 10 seconds, 60 sent at once | 44 passed, 16 refused |

Once its window had passed, the 5-in-10-seconds route answered again. Those are
one run's numbers, and may differ elsewhere and under other traffic. The
windows and the Wrangler entries aren't yet checked against the real edge in
the gate.

Cloudflare documents the binding as approximate, and these are its other terms:

- **Per location.** Each of its locations keeps its own count, so `requests: 5`
  applies roughly in each location a client's requests reach. This hasn't been
  measured from a second location.
- **Not for a strict limit.** Counts update in the background, so requests pass
  the limit, as the table shows. Cloudflare's own answer for a strict limit is
  a limiter on a Durable Object, which Jadpo doesn't build, so a limit that
  must hold is kept in your app's database.
- **An address can be many people.** Many users can share one on mobile
  networks. Prefer `RateLimitKey.caller` where callers sign in, and don't set a
  limit by address so low that a shared address trips it.
- **A namespace id is the whole account's.** Cloudflare says two bindings with
  one `namespace_id` share their counts for a key, across Workers. Two
  deployables of one app didn't in a single measurement (LHR, 2026-11-04), so
  don't rely on either behaviour. Give another app in the account a
  `namespace:` far enough from this one's that its numbers don't meet them.

### When the binding can't be asked

The request is counted in the isolate's own memory, and none fails for it, when:

- the Worker hasn't got the binding;
- the binding throws or rejects;
- it hasn't answered within 500 ms.

Each binding that can't be asked is logged once for each isolate, as
`rate_limits.fallback`, with the binding's name and why (`missing`, `failed` or
`timed_out`), never a key. So an operator sees that a Wrangler file lost its
bindings.

### A Redis store on Workers

With Redis, every instance and every Cloudflare location shares one count, as
native servers do. Choose it when a limit must hold across locations, or count
a window the binding can't.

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

Your servers share one window for each count, timed by Redis's clock, and a
refused client's `Retry-After` is what is left of it. Each count is one key,
`jadpo:rate_limit:` and a hash of what it counts, never the address or the
user's id as written. The key expires with its window.

Every app's keys start the same way, so two apps counting in one database share
their counts. Give each app a database of its own, `/1` or `/2` at the end of
its address, or a Redis of its own where the service has one database.

Natively each of a server's workers keeps one connection open. On Workers each
request opens its own ([A Redis store on Workers](#a-redis-store-on-workers)).

### How a cache is kept

**When Redis fails.** A cache that doesn't answer within a second, refuses or
breaks is left alone for 10 seconds, its reads going to the database. That is
logged once as `caches.fallback`, never with a key.

**Sharing a database.** Two apps sharing one share their caches' generations,
so give each a database of its own.

**The keys,** for when you look inside:

| Key | Holds |
|---|---|
| `jadpo:cache:entry:` and 32 hex digits | One entry, expiring with its `keep:`. The digits are a hash of the query, the caller and the arguments. For a record cache's copy, they are a hash of its entity and the record's `id` alone, since one copy serves every caller |
| `jadpo:cache:generation:<tag>` | A tag's generation, which a clear moves on |
| `jadpo:cache:entries:<tag>` | The set of the entries listed under the tag, kept a day and a minute after its latest entry |

A tag says what a change clears ([What a change clears](05-data.md#what-a-change-clears)):

- an entity, `Product`, for the entries that read it whole;
- for the entries kept apart by values, a value's, `Product:category_id=` and
  32 hex digits of a hash of the value;
- the entity's whole, `Product:*`;
- the fields', `Product:category_id`, which moves with the entity's own on each
  change that knows its values.

**The commands.** A read is one `MGET` of the generations and the entry, and
one more of the tenants' generations for an entry kept apart by tenant. Keeping
an entry is one transaction, `SET` with `PX`, then `SADD` and `PEXPIRE` for
each tag, with the generations read again in the same write. A clear is one
transaction of `INCR`, `SMEMBERS` and `DEL` for each tag, then a `DEL` of the
entries the sets named.

### How an entity is kept

This is how an entity in Redis ([Entities in Redis](05-data.md#entities-in-redis)) is laid out:

| Key | Holds |
|---|---|
| `jadpo:entity:<table>:record:<id>` | The record, as one JSON value, `{"revision":3,"expires":...,"record":{...}}`: the revision Jadpo keeps on it, when it expires by the app's clock, and the record as the API's JSON. It expires `expires_after:` after its last write |
| `jadpo:entity:<table>:unique:<field>:` and 32 hex digits of a hash of the value | The `id` of the record holding that unique value |
| `…:index:<field>:<hash>` | A sorted set of the ids of the records holding an indexed value, which a page reads in order |
| `…:expiry:<field>:<hash>` | A sorted set of when each expires, which a count reads |

A read by `id` is one `MGET`, and a read by a unique field two. A count is one
`ZCOUNT`. A page is one script, run with `EVAL`, that takes the expired ids out
of the sets and gives the next ids with their records. An action's writes
commit as one more script, which checks every record's revision and every
unique value it takes, then makes every change, so no other command comes
between. The scripts are Lua, which Redis, Valkey, Upstash and ElastiCache all
run.

A store that can't answer fails the read or write `unavailable`, since a record
in Redis has no other copy to fall back to.

### When it can't count

When Redis fails, the server, or the Worker's instance, counts in its own
memory for 10 seconds, then asks again. No request fails for it. That happens
when a count hasn't answered within a second, opening the connection included,
when the store refuses, such as over a wrong password, and when the connection
breaks.

Each time the store stops answering is logged once, as `rate_limits.fallback`,
with the connection, why (`unreachable`, `timed_out` or `failed`) and what that
means, never a key. `GET /health/ready` doesn't ask Redis, as it doesn't ask a
cache. `jadpo dev` counts in its own memory whatever the store, since it is one
server, and a route test counts nothing
([What a client sees](#what-a-client-sees)).

## The dev inbox and the health score
<!-- topic: the-dev-inbox-and-the-health-score -->

`jadpo dev` keeps every email your app sends in a local inbox, and scores each
one for the common mistakes that send mail to spam. To write and send one, see
[Email](#email).

### One catcher, kept on disk

Each mail is kept whole, whichever connection `email:` names, in
`build/dev/inbox/` as a JSON file, with its attachments' bytes beside it.
`jadpo email` reads the inbox from another terminal, while `jadpo dev` runs or
after.

- The last 200 mails are kept. Their ids are `mail_<n>`, and an id is never
  given twice, even after `jadpo email clear`.
- A mail package's other operations still go to its fake.
- An SMTP connection's settings that nothing gives get stand-ins, since its server is never reached.

### Codes and links only in the inbox

A mail is kept whole, its sign-in link and code included, because
development needs them. `jadpo dev`'s line for a caught mail names its
id, its email and its address, never its subject or its words, and the
call log never sees it.

### The inbox page

`jadpo dev` serves the page on `127.0.0.1`, on the port after the app's, or on
one the system chooses when that is taken. Its address is on the ready screen
once the app sends mail, and it answers only requests addressed to `localhost`.
The page is read-only, as the console is ([The developer
console](17-debugging-and-review.md#the-developer-console-and-the-application-graph)).

It lists the mail newest first, and looks for new mail every two seconds. For
the mail you choose it shows:

- its HTML, in a sandboxed frame on white, its links opening a new tab;
- its text;
- its links, numbered, with the `jadpo email open` command for each;
- its attachments and its health;
- the command that shows the trace that sent it, `jadpo trace <trace id>`, with
  a button that copies it. `jadpo email show` gives the same ([The request
  timeline in `jadpo
  dev`](17-debugging-and-review.md#the-request-timeline-in-jadpo-dev)).

### `jadpo email`

| Command | What it does |
|---|---|
| `list`, the default | Shows the mail oldest first. `--to` narrows it |
| `show <id>` | Shows the text part, or the HTML with `--html` or when there is no text |
| `links <id>` | Lists the links, numbered from 1 |
| `open <id> <link>` | Opens a link, by number or written out, in `$BROWSER` or the system's opener. Only `http://` and `https://` links |
| `clear` | Empties the inbox |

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

What a template writes from its fields is scored once it is rendered, in the
dev inbox. One `decline` above the type answers every finding there, as a
decline covers its rule on its declaration ([Keeping code as it is, with a
reason](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)).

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

When `email: { connection: }` names a mail package whose `provides/email.jadpo`
declares `domain:`, the command checks that provider's own records instead
([How a package provides a
capability](11-integrations.md#how-a-package-provides-a-capability)):

- **SPF** where the provider's bounces go, `spf: { at: }` under the domain or
  the domain itself, which must also hold its `include:`. Without `spf:`, SPF
  is checked at the domain as above.
- **DKIM** at each of its `selectors:`: a key, or, with `cname:`, a `CNAME` to
  a name matching it, for a provider that keeps the keys. A selector with `*`,
  which each account has its own of, is "not checked" until `--selector` gives
  one matching it. A `--selector` no pattern takes is checked as any key.
- **Return path** at `return_path: { at: }`, an `MX` or a `CNAME` to a host
  matching its `mx:` or `cname:`.
- **DMARC** as above.
- **Alignment**: whether mail the provider sends passes DMARC. One of these has
  to align, or it fails, since DMARC then fails all the provider's mail:
  - SPF aligns when the return path is the domain or, unless the record says
    `aspf=s`, a name under it;
  - DKIM aligns when the provider signs with keys at the domain.

  `aspf=s` keeping SPF from aligning while DKIM does is an alert.

In a name a record points to and in a selector, `*` stands for what differs by
account or region: Resend's return path is an `MX` to
`feedback-smtp.*.amazonses.com`. Each missing or wrong record's fix names the
record to add, its type, where and what it holds, with `*` to be filled in from
the provider's set-up page:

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

The screen says whose records it checked. `--json` gives the provider's name as
`provider`, and which of these as `providerRecords`:

| `providerRecords` | Records checked |
|---|---|
| `checked` | The provider's |
| `none` | The generic ones, for SMTP |
| `undeclared` | The generic ones, because the package declares none |
| `unread` | The generic ones, because the project has errors and its provider can't be read |

The records are asked of the name server `/etc/resolv.conf` names, over UDP,
then over TCP when the answer is cut short. The domain goes nowhere else. The
command exits 0 with its verdicts, and `--json` says whether every record
`passed`.

## SpamAssassin in the health score
<!-- topic: spamassassin-in-the-health-score -->

When SpamAssassin is installed on your machine, `jadpo dev` adds its
rules to each mail's health score. Without it, the score is Jadpo's own
eight checks ([The dev inbox and the health score](#the-dev-inbox-and-the-health-score)).

### When it runs

`jadpo dev` runs `spamassassin` from the `PATH` on each mail as it catches it,
and keeps what it found with the mail. A mail is never scored again.

- **Nothing leaves your machine.** It runs with `-L -t -x` and
  `bayes_auto_learn 0`: no network tests, no preferences made and nothing
  learnt. Jadpo never runs `spamc`, whose daemon's network tests aren't Jadpo's
  to switch off.
- **Nothing it read is logged.** The mail goes to its standard input only, as
  the SMTP driver writes it, with the `Message-ID:` a submission server adds.
  Its standard error is thrown away.
- **A slow run** is given up after 30 seconds.

### What is kept

Jadpo keeps SpamAssassin's score, the score it calls spam at, and each rule
that matched with its points and description, the most points first. A line
quoting the mail (`[URIs: …]`) is left out. Decimals stay as SpamAssassin wrote
them, as text in `--json`.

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

## Mail packages, partials and `email.sent`
<!-- topic: mail-packages-partials-and-email-sent -->

This topic has the exact rules for partials, `email.sent` in tests and a mail
package that fills the `email` capability. Read it when you write a mail
package, or a test of your mail surprises you. To write and send an email, see
[Email](#email).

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

Through a mail package, each `File` field of an email gives `max_size:`, and
their sum is at most the package's limit (`email.attachment_limit`). A field of
several files, or of a file's bytes, gives the most its files hold in all:
`sheets: List<File> { max_size: 5mb }`. A send whose attachments are larger
still is refused as `message_rejected` before it goes out. Through SMTP, which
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

Your app can send its own magic-link email instead of Jadpo's, at level 4 or
level 5 of [Built-in emails](#built-in-emails). This topic says how Jadpo fills
and sends it. The checks are in [Magic links](08-identity.md#magic-links).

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
`MagicLinkEmail`'s fields are copied only into an email. What your own sending
does with the link and the code is up to you, as with any value you send a
provider. In development that call is logged with its values, as every provider
call is ([Provider calls in development: `jadpo
calls`](17-debugging-and-review.md#provider-calls-in-development-jadpo-calls)).

## Jadpo's own magic-link email
<!-- topic: default-magic-link-email (was jadpo-s-own-magic-link-email) -->

With nothing written, Jadpo sends its own magic-link email, level 1 of
[Built-in emails](#built-in-emails). This topic says how that email is written,
looks and is sent.

### Written by the runtime

The runtime writes the email's HTML and text from Jadpo's seven email messages,
each worded in the email's locale: your app's rewording first, then Jadpo's.
`{app_name}` is the application's `display_name:`, and `expires_in` is the
duration in words in that locale, such as "15 minutes". Without `locales { }`
the email is in `en_gb`, in Jadpo's wording.

### How it looks

The email is one neutral column at most 480 pixels wide, with inline styles
only and no images or fonts. Colours are left to the reader's mail client,
except the button's: a dark fill, `#1f2937`, under white text, a contrast of
about 15:1. In order, it has:

1. the heading;
2. the line naming the address;
3. the button;
4. the code line, the six digits set apart, monospaced, spaced and never
   wrapped, so they read and copy easily;
5. the expiry and ignore lines, a size smaller.

The text part has the same lines, with the link written out. The whole email is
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

An email's templates are checked when you compile and rendered when the email
is sent. This topic has the exact rules, for when a template is refused or a
mail doesn't read as you expected. To write and send one, see [Email](#email).

### Rendered when it is sent

The outbox keeps an email's fields as its payload: its type's contract
JSON, within the outbox's 64 KB limit
([Limits and runtime faults](12-jobs-and-events.md#limits-and-runtime-faults)).
Its delivery renders it as it is sent: its templates, its subject and
its attachments. A rendered body never fills the outbox, and a retry
renders the same text from the same fields.

### A template is a callable

Each `.html` and `.txt` is checked as a pure callable taking its email's
fields, with `to` and `locale` first, so its expressions are Jadpo's own. The
layout's takes `content`, `subject` and `locale`. A prompt's text is read the
same way ([Prompts as files](21-ai.md#prompts-as-files)).

### At least one template

An email has an `.html`, a `.txt` or both. These are
`email.template_missing`: an email with neither, a template named after
no email, and a file in `shared/emails/` other than the layout's two.

### What a template may do

| Allowed | `template.not_allowed` |
|---|---|
| Literals, its names and their fields, enum values | Building a value |
| Comparisons, `and`, `or`, `not` | Arithmetic |
| Translations and `text.format`, in the email's locale when `locale:` is left out | Any other call |
| | Reading a setting or a constant |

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

Every call that leaves your app's process, to a capability or to a provider,
goes through one entry point in the runtime. So it is always logged, always
faked in tests, and never repeated when repeating isn't safe. Read this topic
when a call was parked, refused or not sent again and you want to know why. It
is how these are carried out:

- [Capabilities the built-in services use](#capabilities-the-built-in-services-use);
- [A send whose outcome is unknown](#a-send-whose-outcome-is-unknown);
- [Outside calls hold no transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction).

### One way out

A driver is named by the connection it serves ([Connecting in
`app.jadpo`](11-integrations.md#connecting-in-appjadpo)) and answers in one of
five ways:

| Answer | Then |
|---|---|
| A value | The call gives it |
| One of its operation's own failures | The call maps it |
| *Surely did nothing* | `unavailable`, and it may be sent again |
| *May have acted* | [`outcome_unknown` or `unavailable`](#outcome_unknown-only-where-a-repeat-could-act-twice) |
| *Misconfigured* | `misconfigured` |

A call to a connection that no driver fills is `misconfigured` and is
never sent.

### Logged without its values

Each call is logged as it goes out, and again when it is answered. The log has:

- its connection and operation;
- whether it may be sent again: it changes nothing, it changes something under
  a key, or it changes something with no key;
- where its answer came from (the driver, a fake or a replay);
- when it went out, how long it took, and how it ended.

The log never has the call's input or its answer, which can hold secrets and
personal data. In development, `jadpo dev` keeps the full values apart for
`jadpo calls` ([Provider calls in development: `jadpo
calls`](17-debugging-and-review.md#provider-calls-in-development-jadpo-calls)).

### Recorded and replayed

A recording keeps each call's answer, in order, and a replay gives the answers
back without the calls going out. A replayed call that isn't the recording's
next one is refused before it goes out.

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

A delivery is parked as `outcome_unknown` for an operator when its send may
have acted and has no key ([What an operator
sees](12-jobs-and-events.md#what-an-operator-sees)). That happens when:

- its driver said so;
- its run's time ran out while the send was out;
- its worker was lost while it was out. An unkeyed send is marked `sending` on
  its delivery record before it goes out, so the sweep parks it instead of
  claiming it again.

What happens in the other cases:

- **A subscriber's action** that sent such a call and then ended in a
  way that is otherwise retried, such as a store that couldn't be
  reached or its time running out, is parked too, since a retry would
  send the call again. One that fails for good stays `failed`.
- **After a concurrent change**, an action that sent such a call is never run
  again ([All-or-nothing actions and concurrent
  changes](06-reads-and-writes.md#all-or-nothing-actions-and-concurrent-changes)).
  It stops as `outcome_unknown`, which a route keeps for its client's key and a
  delivery parks ([Several changing calls in one
  action](12-jobs-and-events.md#several-changing-calls-in-one-action)).
- **A send under a key**, or one that surely did nothing, is retried as
  any delivery is.
- **A lost worker.** A subscriber's action whose worker is lost while its call
  is out is handled by the step record ([Several changing calls in one
  action](12-jobs-and-events.md#several-changing-calls-in-one-action)). One
  lost with a [Matter
  command](11-integrations.md#commands-that-are-safe-to-send-again) out that
  steps a value, such as `toggle`, has its delivery parked, as an unkeyed
  send's is: the delivery is marked `sending` before the command goes out.
- **An outcome that couldn't be kept.** A Matter command's outcome is
  written to its log. When it can't be, a command that steps a value is
  `outcome_unknown`, whatever the device answered.
- **A schedule's run** has no retry to stop, since its next run is the
  next tick's, so its run record keeps how it ended.

### No call inside an open transaction

Make an outside call before the action's first write. One made after it, while
the transaction is open, is refused before it goes out, with a fault naming the
call. The compiler proves the order ([Outside calls hold no
transaction](06-reads-and-writes.md#outside-calls-hold-no-transaction)). What
the action has only read is a snapshot, which the call closes. Calls made by a
batch's items run inside their batch's transaction, and are refused the same
way.

### Fakes wrap the host

A test's fake, and `jadpo dev`'s, puts a scripted driver in place of some
connections and leaves everything else as it is.

## File fields, `put`, `read` and the disk driver
<!-- topic: files-put-read-and-the-disk-driver-in-development -->

This topic has the exact rules for a `File` field, `store.put` and
`store.read`, and where `jadpo dev` and tests keep files. Read it when a write
is refused or a read is too large. To use them, see [Files](#files).

### What a `File` holds

A `File` holds the connection its bytes are in, the key the runtime made for
them, its name (none for one `store.put` made), its size, its `FileType` and
the hash of its bytes. It is kept as its JSON in a `jsonb` column. Only the
runtime builds one: `File { ... }` is `type.not_record`.

**Coming in.** Nothing from outside carries a `File`, which would let the
sender name any file. It is `type.batch_input` in:

- an `Input` or a route's placeholder;
- an operation's `output:` or `wire_output:`;
- a webhook's event, or an event a queue lists.

**Going out:**

| Where | Sent as |
|---|---|
| A route's `output:`, or a failure's `client:` | A [signed link](#downloading) |
| A person's [export](15-personal-data.md#export) | A signed link for each `File` it reaches |
| An operation's `input:`, or a webhook's `reply:` | Its bytes, Base64 in the JSON as a `FileContents` is, never its store or key ([Types](11-integrations.md#types)) |
| A failure's `internal:` field | Nothing: it stays on the server, and may hold one |

A file sent as its bytes is read whole as the call is made, or once the reply's
action has committed, and held to `store.read`'s 10 MB. A larger file, or one
whose bytes are gone, is a fault, and nothing is sent.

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
| A template | `template.value_invalid` |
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

| When | What you get |
|---|---|
| The store has no room | `storage_full`, the call's one condition, which its `attempt` maps to a failure of kind `unavailable`. `invalid:` doesn't cover it |
| The store can't be reached | The runtime's own `unavailable` |

### What a write checks

A `File` is kept in a field only when it fits the field's settings.
Every `create`, `update` and patch that sets a `File` field checks,
before its statement runs, that the file is:

1. in the store the field's `store:` names;
2. of a type its `types:` lists, when it lists any;
3. no larger than its `max_size:`.

A file that breaks one stops the write with the fault `file_refused`, naming
the field and what didn't fit, and nothing the action wrote is kept
([Defects](04-failures.md#defects)). It is a fault, not a failure, because the
action itself gave `put` the bytes, the type and the store. To fix it, bound
the bytes before the put, such as by the `max_length:` of the text they are
made from, or change the field's settings.

Clearing a field, or a patch that leaves it out, checks nothing.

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

### Files in a test

In a test, one in-memory store serves every connection ([Provider calls and
capabilities in
tests](13-testing.md#provider-calls-and-capabilities-in-tests)), and a file
helper's run reads two rows a batch. `fixture_file` keeps a file from the
test's domain's `fixtures/files/` in it, and `fakes: { <store>: unavailable }`
or `storage_full` makes it fail every call, or every write, for the rest of the
test ([Files](13-testing.md#files)).

## How an export writes its file
<!-- topic: export-file-pieces (was files-an-export-s-pieces) -->

You need this topic only if you work on a store of files. A large export is
written a page of rows at a time, and each page is a piece of the file. This is
what that asks of the `files` capability ([How an export's run is
kept](12-jobs-and-events.md#how-an-exports-run-is-kept); [Data
formats](19-standard-library.md#data-formats-json-csv-tsv-and-json-lines)).

### Writing the pieces

Each page's rows are written by an ordinary keyed `put`, under a key
made from the file's own key, so each piece is found from the file's key alone.

Two more operations are each a keyed call:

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

Some uploads arrive as gzip files, such as a supplier's `.csv.gz`. A format
helper reads one when you give it `max_unpacked_size:`, the most text it may
unpack to. This topic has the rules ([Compressed
uploads](#compressed-uploads)).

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

The packed bytes are read from the store a window at a time, and unpacked only
as far as a page needs. gzip can't be entered part way. So a runner that picks
up a run unpacks the file from its start to the run's position, discarding what
comes before.

### A file that isn't gzip

A file that isn't gzip is read as it is, whatever `max_unpacked_size:`
says, so one helper serves uploads that are packed and ones that
aren't.

## Flag rules: declaring, reading, testing
<!-- topic: flags-declared-read-and-tested -->

This topic has the exact rules for declaring a flag, reading it and covering it
in tests, for when `jadpo check` refuses one. To use flags, see [Feature
flags](#feature-flags).

A flag in `flags { }` is a `Bool` or an enum whose variants carry no data. Its settings:

| Setting | Required | Value |
|---|---|---|
| `default:` | Yes | Written as a test's `flags:` writes a value |
| `owner:` | Yes | Text in quotes |
| `expires:` | Yes | A date in quotes, `"2027-01-31"` |
| `client:` | No | `true` or `false`: whether `GET /flags` answers it ([`GET /flags`](#get-flags)) |
| `by:` | No | What its rules are decided by: `FlagKey.user`, the default, or `FlagKey.tenant`, which needs a `tenant:` in root policy |
| `experiment:` | No | A block with one `goal:`, an action that a route runs. It needs `analytics: true`, and doesn't go with `by: FlagKey.tenant` |

A flag that breaks one of these, or is declared twice, is `flag.declaration_invalid`.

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

`jadpo_flags` holds a row for each flag that has been changed:

- everyone's value, `NULL` for the `default:`;
- the named users' values, an object of each user's `id` to a value;
- the named tenants' values, `tenants`, the same by tenant, on a flag decided by tenant;
- the shares, an array of `[value, percent]` pairs in order, each a whole percentage.

A value is `true` or `false`, or a variant's name. A flag with no row, and a
value no variant has any more, give the `default:`.

Each server reads the table at most every five seconds, as a request or a tick
begins, so a change applies within ten seconds. A read that fails keeps what
the server had, or nothing, which gives every flag its `default:`, and the next
is tried five seconds later.

The first flag an operation reads fixes the state for the rest of it. Each
flag's value is worked out once per operation, and a flag decided by tenant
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

A flag with `experiment:` places the visit the same way, by its [visit's
code](#visits). A named user keeps their own value and isn't counted. A request
with no code, and every request while today's key can't be read, gets everyone's
value and isn't counted.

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

Each change writes a row of `jadpo_flag_changes` in the same statement as the
change, or on D1 in the same batch. The row holds:

- when, the flag, and `set` or `reset`;
- its state before and after (`value`, `users`, `shares`, and `tenants` when it names any);
- the name the operator's machine gives (`USER`, else `LOGNAME` or `USERNAME`);
- the database role PostgreSQL authenticated (`session_user`), which the
  statement reads itself so it can't be faked. D1 has no roles, so its rows
  hold `d1`.

The screen shows both names. A row is kept for good, since a flag's history is
what a reviewer reads when a release went wrong.

**Two operators at once.** A change is made only to the row as it was read. So
one acts and the other is told it changed (`flags.unavailable`).

**Erasing a person** takes their `id` out of both tables
([Erasures](15-personal-data.md#erasures)). A change stays, without them, and a
flag that named only them has no named users left. In the store that holds
their own record this is part of the statement that erases them. In another
store it follows after the commit ([Records in another
store](15-personal-data.md#records-in-another-store)). The replay at every
start reaches both, so a restored backup is erased too. It moves the row's
`set_at` on, so an operator who read a row before an erasure can't write the
person back.

There is no production guard and no prompt. A change is logged, reversible and
reaches every server within ten seconds.

### Ready to remove

A flag is ready to remove when every caller gets one value (each named
user's or tenant's, each share's with a percentage above 0 and everyone's
are the same) and its row last changed seven days ago or more. A flag never
changed has no row, so it is never marked: it hasn't been released.

### Both values tested

A read of a flag that the tests don't give every value is
`flag.value_untested`, an error at the read, naming the values missing. It
can't be declined.

`jadpo check` follows the calls each test makes, through the actions and
fixtures it reaches and the routes it sends requests through (their `run:` and
the action it runs). It counts every `flags.<name>` in the bodies it reaches,
whichever branch of them it takes. A test gives each flag its `flags:` value,
or the `default:`. A test's own read of a flag isn't counted.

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

Each API with a record gets `GET <prefix>/flags` while a flag has `client:
true`. It is authenticated as the API's routes are, and sent with
`cache-control: no-store`.

- **Its answer** is a JSON object of each `client: true` flag by name, worked
  out for the caller as an action's read is: a `Bool` as `true` or `false` and
  an enum as its variant's name.
- **In OpenAPI** it has a schema, the enum's values listed.
- **A route the app writes at that path** is `route.path_overlap`.

A flag decided by tenant is answered only for `?tenant=<id>`, worked out for
that tenant, and only to a signed-in user holding a membership in it, in any
role that counts for how they signed in.

- **For anyone else** it is left out of an answer that is otherwise the same,
  with the same status, whether the tenant exists or not. A store that can't be
  read leaves it out too.
- **A `tenant` that isn't a `Uuid`** is `invalid_input`, as for any route.
- **In OpenAPI** `tenant` is an optional query parameter, and such a flag an
  optional property. The API's record lists `query tenant: Uuid` and the flag
  `by tenant`.

## What Jadpo generates from thresholds
<!-- topic: monitoring-thresholds-generated -->

`jadpo check` turns your thresholds into rules a monitoring tool can load. This
topic has the exact rules and what it writes, for when a threshold is refused
or you connect the rules to a tool. To write a threshold, see
[Monitoring](#monitoring).

### Where they are read

A domain has one `thresholds { }`, in its `monitoring.jadpo`; a second,
or one in any other file of a project, is
`threshold.declaration_invalid`. A loose file may hold one, watching
what the loose files declare. A threshold's name is unique in its
domain, and its subject, as an acceptance names it, is
`<domain>.<threshold>`.

### In the deployable

Every deployable holds the per-request limits, `duration:` and `queries:`. The
`telemetry:` section judges each request by them: one that goes past either has
its whole trace sent (`Trace.slow`).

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

The rules read the metrics the runtime sends, under the names a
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
| Email | Built: templates, the shared layout, attachments and [bulk mail](#bulk-mail) ([Email](#email), [Email rules: templates and sending](#email-rules-templates-and-sending)). |
| Jadpo's own magic-link email | Built, at all five levels ([Jadpo's own magic-link email](#jadpos-own-magic-link-email), [Your own magic-link email](#your-own-magic-link-email)). |
| The privacy emails | Built, each at the five levels ([Every built-in email](#every-built-in-email)). |
| Mail packages | Built ([Mail packages, partials and `email.sent`](#mail-packages-partials-and-emailsent)). |
| The dev inbox and the health score | Partly built: the inbox, `jadpo email`, the score and `jadpo email check-domain` ([The dev inbox and the health score](#the-dev-inbox-and-the-health-score)), with SpamAssassin's rules ([SpamAssassin in the health score](#spamassassin-in-the-health-score)). Not built yet: the inbox page as part of the developer console, with a trace page of its own to link each mail to. |
| Rate limits | Partly built: the default limits, `rate_limit:` on a route or an API, [turning one off](#turning-a-limit-off-rate_limit-none), and both stores, [Redis](#the-redis-driver) and [Cloudflare's binding](#rate-limits-on-workers). The binding's windows, the Wrangler entries and what its documentation says of locations and accuracy aren't yet checked against the real edge. |
| Caches | Built, in Redis natively and on Workers, and in `Driver.memory` natively ([Cache drivers and what a cache may hold](#cache-drivers-and-what-a-cache-may-hold), [How a cache is kept](#how-a-cache-is-kept)). |
| Outside calls | Built ([How every outside call is made safe](#how-every-outside-call-is-made-safe)). |
| Files | Partly built. Built: [the disk driver](#the-disk-driver), [the S3 driver](#the-s3-driver), `File` fields, `put` and `read` ([File fields, `put`, `read` and the disk driver](#file-fields-put-read-and-the-disk-driver)), [deleting and erasing](#deleting-and-erasing), [downloading](#downloading), [uploading](#uploading), whole or [in parts](#large-uploads-go-in-parts), [exports](#how-an-export-writes-its-file), [gzip](#reading-gzip) and [`jadpo files`](14-tooling.md#jadpo-files). Not built yet: image variants and scanning, when an app needs them. The application's `scanning:` is `toolchain.not_built_yet` where it is written. |
| Flags | Built: declaring, reading and testing ([Flag rules: declaring, reading, testing](#flag-rules-declaring-reading-testing)), changing and removing ([Flag rules: changing, listing, removing](#flag-rules-changing-listing-removing)), and [flags decided by tenant](#a-flag-for-each-tenant). |
| Audit | Built ([Audit trail](#audit-trail), [What an audit trail keeps](#what-an-audit-trail-keeps)). |
| Search | Built, on PostgreSQL ([Search](#search)) and in an engine ([An engine instead of PostgreSQL](#an-engine-instead-of-postgresql)), with `jadpo search reindex`. |
| Documents | Built, as HTML ([Documents](#documents)) and as PDFs through a hosted API's package or Gotenberg's ([PDFs](#pdfs)). |
| Bot protection | Built ([Bot protection](#bot-protection)), with packages for Cloudflare Turnstile, hCaptcha and Google reCAPTCHA ([Jadpo's bot-check packages](#jadpos-bot-check-packages)). |
| The bot-check packages on the registry | Not built yet: `@jadpo/turnstile`, `@jadpo/hcaptcha` and `@jadpo/recaptcha`. The three packages are held with Jadpo's tests until each has a repository of its own under jadpo-dev. |
| Analytics | Built ([Analytics](#analytics)). |
| Trying versions on visitors | Built ([Trying versions on visitors](#trying-versions-on-visitors)). |
| Outgoing webhooks | Built ([Outgoing webhooks](#outgoing-webhooks)). |
| The `telemetry:` section | Partly built: sending traces, metrics and logs from a server and from a Worker, custom metrics, and reading them in development ([Telemetry](#telemetry)); [the manifest protocol](#the-manifest-protocol); and [trace context from outside](#trace-context-and-request-ids-from-outside) and [to the apps it trusts](#jadpos-own-calls-to-the-apps-it-trusts). Not built yet: telemetry in the developer console. |
| Path IDs | Built ([Path IDs](#path-ids)), with path coverage in `jadpo test` and production counts in the approval report ([What the graph and production evidence add](17-debugging-and-review.md#what-the-graph-and-production-evidence-add)). |
| Monitoring thresholds | Partly built: writing and checking thresholds, and the rules made from them ([What Jadpo generates from thresholds](#what-jadpo-generates-from-thresholds)). Not built yet: starting values from production, and an agent's proposals through the command line's JSON. |

## Errors

- [`analytics.invalid`](../errors/analytics.invalid.md)
- [`connection.disk_path_invalid`](../errors/connection.disk_path_invalid.md)
- [`data.file_field_invalid`](../errors/data.file_field_invalid.md)
- [`type.file_read_too_large`](../errors/type.file_read_too_large.md)
- [`email.template_missing`](../errors/email.template_missing.md)
- [`template.value_invalid`](../errors/template.value_invalid.md)
- [`template.not_allowed`](../errors/template.not_allowed.md)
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
