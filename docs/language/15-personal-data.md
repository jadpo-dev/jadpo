---
title: Personal data
area: 15
status: decided
checked-with: this checkout's jadpo on every gate run
---

# Personal data
<!-- topic: personal-data -->

Your app says which data is about a person, and Jadpo does the rest: it
exports that data when the person asks for a copy, erases it when they ask
to be forgotten, deletes it when its time is up, and reports where it
lives. The aim is that requests under GDPR, UK GDPR and CCPA/CPRA work out
of the box. Built so far: `person: true`, the check that erasure can find
every field marked `personal:`, and [retention](#retention), which deletes
data when its time is up. [Erasure](#erasure) reaches a person's records
in every store, the bytes of their files included and their own record
kept field by field where it must be, and asks each provider that can
erase to erase them too; a log keeps them erased after a restore.
[Export](#export) gives everything held about a person, their files as
signed links, and [data requests](#data-requests) let a person ask for
either. `personal:` is also read for
[the AI page's](21-ai.md#personal-data-sent-to-a-model) check of what
reaches a model, and [the report](#the-personal-data-report) lists what each
person entity holds, who may read it, how long it is kept, what erasure does
to it and where it goes. A
retention, an erasure or an export this compiler can't carry out in full
is `toolchain.not_built_yet` where you write it, so none can be mistaken
for working ([What is built](#what-is-built)).

The law asks a few things of an app:

- Keep only the personal data you need, for as long as you need it (GDPR
  Article 5).
- Give a person a copy of everything you hold about them, in a
  machine-readable form, within a month (Articles 12, 15 and 20).
- Delete it when they ask, unless the law makes you keep some of it, such
  as invoices (Article 17).
- Build this in from the start (Article 25), keep a record of what you
  hold and why (Article 30), and protect it (Article 32).

CCPA/CPRA gives Californians the same rights to know and to delete. Each of
these needs the app to know which data is personal and whose it is. That
is the one fact Jadpo asks you to write down.

| Capability | What you write | What the compiler does | Built yet |
|---|---|---|---|
| Marking | `personal:` on a field; nothing on an `Email`, a `PhoneNumber`, a name or a `PostalAddress`, which are personal data already | Hashes it in logs, lists it in the report | Yes: read for the AI check and the report's connections, checked that erasure can find it, and hashed in logs and histories ([Marked fields in logs](#marked-fields-in-logs)) |
| The person | `person: true` on an entity | Finds every record that belongs to them | Yes |
| Erasure | `erase:` on references it can't work out, and where its log is kept | Generates `User.erase(id)` across every store and cache | Partly: in every store and cache and at each provider, with `PersonErased` and the erasure log |
| Export | nothing | Generates `User.export(id)` | Yes, with the routes under [Data requests](#data-requests) that send one |
| Retention | `retention:` on a field or entity | Clears or deletes it when the time is up | Yes, on an entity, its fields and an event's or an email's fields |
| Report | nothing | Writes `build/report/personal-data.md` | Yes |

## Marking personal fields
<!-- topic: marking-personal-fields -->

A field that identifies or describes a person says so in its block, with
`personal:` and one category from a fixed list. The category decides how
carefully the compiler treats the value. Here a user's display name
identifies them, and their email address is contact data without saying so
([Contact details and names need no mark](#contact-details-and-names-need-no-mark)).

`domains/accounts/entities/user.jadpo`:

```jadpo check project=marking file=app.jadpo hidden
application {}
```

```jadpo check project=marking file=domains/accounts/entities/user.jadpo migrate=initial
type DisplayName = Text {
    max_length: 80
}

entity User {
    id: Uuid
    email: Email {
        unique: true
    }
    decline data.personal_unread: "Read by the profile screen, which this example leaves out"
    display_name: DisplayName {
        personal: PersonalData.identifying
    }

    person: true
}
```

The `decline` line stands in for the code that reads the name: this example
shows the entity alone, and a marked field nothing reads is an error
([What the compiler checks](#what-the-compiler-checks)).

`Email` and `PersonalData` are built in. `DisplayName` and `User` are defined
here. `person: true` says each `User` record is a person, so erasure can find
the marked field ([The person](#the-person)).

Every marked field needs a category: there is no bare `personal: true`, and
you can't add categories of your own. These are the fourteen:

| `PersonalData.` | For | Sensitive |
|---|---|---|
| `identifying` | Names, usernames, account numbers | |
| `contact` | Email, phone, postal address | |
| `financial` | Bank and card details, income, purchases | |
| `online` | IP address, device and cookie identifiers, browsing | |
| `demographic` | Date of birth, gender, nationality | |
| `government_id` | Passport, national insurance, driving licence | yes |
| `location` | Precise location | yes |
| `health` | Physical or mental health, including disability | yes |
| `biometric` | Fingerprints, face data used to identify | yes |
| `genetic` | Genetic data | yes |
| `beliefs` | Religion, political opinions, trade union membership | yes |
| `ethnicity` | Racial or ethnic origin | yes |
| `sex_life` | Sex life or sexual orientation | yes |
| `criminal` | Criminal convictions and offences | yes |

"Sensitive" covers GDPR's special categories (Articles 9 and 10) and the
extra ones CCPA/CPRA lists: government IDs and precise location.

`personal:` goes on a field of an entity, an event or an email, or of an
object, input or output a package declares, wherever Jadpo keeps or sends the
value. A provider package marks
what its API takes and gives, so an app sees what it is sending and
receiving without reading the provider's documentation. Here the package
says a customer's phone number is contact data, whatever the app fills it
with:

```jadpo fragment
// packages/stripe/v2024_06_20/types/customer_request.jadpo
/// A customer to create.
public type CustomerRequest = Input {
    phone: Text {
        personal: PersonalData.contact
    }
}
```

The category is checked the same way everywhere (`type.setting_value`). An
app's own object, input or output carries no mark
(`type.unknown_setting`): it holds what a marked field gave it, and
Jadpo follows the value back to that field.

### Contact details and names need no mark

These standard types are personal data without a `personal:`, on a field of the
type or of one built on it, and so is a value of one wherever it goes:

| Type | Counts as |
|---|---|
| `Email`, `EmailWithName` | `PersonalData.contact` |
| `PhoneNumber` | `PersonalData.contact` |
| `PostalAddress` | `PersonalData.contact` |
| `PersonName`, `GivenName`, `FamilyName` | `PersonalData.identifying` |

- It is hashed in logs, and [the report](#where-personal-data-goes) lists each
  connection it reaches, the address an email is sent to among them. A
  connection that can't erase it needs
  [an acceptance](#erasure-at-providers).
- A model is sent one only where `ai: { personal_data: { allowed: } }` lists its
  category
  ([Personal data sent to a model](21-ai.md#personal-data-sent-to-a-model)),
  [a public cache](07-http.md#answers-that-never-change) can't keep one, and an
  [audited entity](16-built-in-services.md#audit-trail) keeps one as a keyed
  hash, as logs do.
- Erasure clears it as it clears a marked field, so on a record erasure keeps
  it is optional, or says `erase: Erasure.retained` on a person's own record
  ([Erasure](#erasure)).
- [The first record](18-records-and-manifest.md#what-a-first-record-holds) that
  lets anyone read one, with no sign-in, says so to a person.

Here an order is kept when its buyer is erased, and what it was sent to goes:

```jadpo check project=contact-details-cleared
entity User {
    id: Uuid
    email: Email

    person: true
}

entity Order {
    id: Uuid
    buyer_id: User.id? {
        on_delete: OnDelete.cleared
    }
    recipient: PersonName?
    ship_to: PostalAddress?
    delivery_phone: PhoneNumber?
}
```

Written `delivery_phone: PhoneNumber`, it couldn't be cleared
([`data.erase_field_required`](../errors/data.erase_field_required.md)):

```jadpo check project=contact-details-not-optional expect=data.erase_field_required
entity User {
    id: Uuid
    email: Email

    person: true
}

entity Order {
    id: Uuid
    buyer_id: User.id? {
        on_delete: OnDelete.cleared
    }
    delivery_phone: PhoneNumber
}
```

```text output
error: Erasing a `User` can't clear `Order.delivery_phone`
 --> main.jadpo:13:5
   |
10 |     buyer_id: User.id? {
   |     -------- keeps the record without the person
13 |     delivery_phone: PhoneNumber
   |     ^^^^^^^^^^^^^^ personal data that can't be `none`
  reason: `buyer_id` is `OnDelete.cleared`, which means `Erasure.anonymised`: erasing a `User` keeps each order that refers to them, clearing the reference and every marked field. `delivery_phone` is a phone number, which counts as `PersonalData.contact`, and only an optional field (`PhoneNumber?`) can be cleared.
  next: Make `delivery_phone` `PhoneNumber?`, or say `erase: Erasure.deleted` on `buyer_id` to delete the order instead (human)
  rule: data.erase_field_required
  help: https://jadpo.dev/docs/errors/data.erase_field_required

check failed: 1 error, 1 file
```

The other standard types that are personal data, such as a `PostalCode` or a
`Username`, are hashed, listed and checked the same way, and erasure clears
them only when marked.

A business's own address, phone number or manager's name is one of these too,
and there is no mark that says one isn't personal data. Nothing here stops one
being kept: an entity erasing a person never reaches may hold it, as a shop may
hold its own phone number
([What the compiler checks](#what-the-compiler-checks)). It is listed as any
other is, a person reads the notice and goes on, and a connection it reaches
takes a one-line acceptance. On a record erasure keeps it is cleared like a
person's, so a shop's number belongs on the shop, not copied onto each order. A
category written on one, `personal: PersonalData.contact` or any other, is read
as on any field.

### Marked fields in logs

A marked field is written to logs as a keyed hash, whatever its type, and so
is an `Email` or another standard type that is personal data with no mark. So a
marked `date_of_birth: CalendarDate` is hashed, though
[logs](04-failures.md#logging) otherwise show dates and numbers as
values, and so is a marked field in a failure's context. The marking, not
the type, decides.

The hash covers the UTF-8 bytes of the value's canonical text, as
`text.from` gives it: `2026-10-25` for a date, `GBP 10.50` for an amount.
A type with no single text form, such as a `PostalAddress`, is hashed from
its JSON as `json.write` writes it. So one value hashes the same in every
log and on both executors, because every boundary goes through
[the standard types' contract](19-standard-library.md#what-every-standard-type-can-do).

The key is the deployment's `JADPO_LOG_HASH_KEY`. With it unset, a process
makes a key of its own: nothing is lost but matching a hash across
processes, or a Worker's across isolates, and `runtime.started` says so with
`log_hash_key: "per_process"`. `jadpo test` keys it itself.

A hash reads `hmac-sha256:` and sixty-four hex digits. A failure's log
event gives a field of no single text form from its plain JSON, field by
field. A `Password`, a key or a secret goes in no log, hashed or not, even
if a failure's field holds one.

A recording of a failing request, which a deployment can log for `jadpo
replay`, keeps personal data the same way: each marked field, each field
of a standard type that is personal data and each placeholder of such a
type, wherever the request's input, records and provider answers hold it,
as its keyed hash, and a secret as its type alone. The replay gives each
hash a generated value of its type, the same one wherever the hash
recurs
([Replaying a production request](17-debugging-and-review.md#replaying-a-production-request)).

### Sensitive fields

A sensitive field is never put in a cache, and every read of one is
recorded in the [access records](#access-records). A
[record cache](05-data.md#a-record-cache) leaves it out, so a route's read
that gives one goes to the store, and a query giving one can't take a
`cache:` of its own (`query.cache_invalid`).

### Records a person owns

You don't mark every field of a record a person owns. A todo's title is
the user's data because the todo belongs to them (see
[The person](#the-person)), so it is exported and erased with them. Mark
only the fields whose value points at, or describes, a person.

### What a package sends

A provider package says, for every field it sends to its provider, whether
the field can hold personal data, so an app sees where its people's data
goes before it calls the package. Each field of a type an operation sends,
however deep, carries one of three labels:

- **A category**, `personal: PersonalData.contact`: the field holds
  personal data, or may, as free text such as a message's body holds
  whatever the app puts in it.
- **A standard type that is personal data** whatever holds it, such as
  `Email` or `PersonName` ([Contact details and names need no
  mark](#contact-details-and-names-need-no-mark)), which needs no mark.
- **`personal: none`**: the field never holds personal data, such as a
  currency, an amount or the provider's own `id` for a product.

```jadpo fragment
// packages/tidepay/v1/types/charge_request.jadpo
/// A charge to make.
public type ChargeRequest = Input {
    amount: Money {
        personal: none
    }
    memo: Text {
        personal: PersonalData.financial
    }
    receipt_email: Email
}
```

- **A field holding an object needs no label of its own**: the object's
  fields carry theirs, however deep, through a list, an option or a map's
  values. A field holding anything else carries one, an enumeration or an
  `AnyObject` among them. What a package receives needs none.
- **The publishing bar refuses a field with no label**
  ([`package.personal_unlabelled`](../errors/package.personal_unlabelled.md)),
  and so does `jadpo check` in the app's own integration, so it can be
  published unchanged. The importer adds no label it would have to guess,
  beyond the standard types it maps by name, and lists each field it
  leaves under "To check".
- **`none` is only for what a package sends, and only where it can be
  true.** On an entity's, an event's or an email's field, or on a field
  of a standard type that is personal data, such as `receipt_email:
  Email`, it is `type.setting_value`.
- **An app can't send personal data into `none`.** A value that is
  personal data, from a marked field or of a standard type that is, given
  to a field labelled `personal: none` is
  [`data.personal_into_unmarked`](../errors/data.personal_into_unmarked.md),
  naming the field, the operation and its host, however it got there: built
  into text, passed through a function, or given to a package's action
  that puts it there. What only decided the value isn't sent in it. You
  can decline it with a reason, above the action or function, which
  [the personal-data report](#where-personal-data-goes) lists.
- **A label counts in the app.** A value the package labels personal is
  personal data in the app whether or not the app marked it.
- **The registry shows every label** on the package's page, and the
  release's facts list every field labelled `none` beside the marked
  ones, for each host it reaches (`not_personal`), as `jadpo package
  check` does. A label moved from a category to `none` is a change in the
  release's change record (`marked_not_personal`).
- **An installed package published before labels** keeps working: a
  field it left unlabelled counts as one that may hold personal data.

## The person
<!-- topic: person-entities (was the-person) -->

An entity that represents a person says `person: true`. The law calls this
person the *data subject*: the one the data is about. Most apps have one
such entity, `User`. You can have several, so a clinic might also have
`Patient`, and a shop a guest `Customer`.

```jadpo fragment
entity User {
    ...
    person: true
}
```

You don't list which records belong to the person. A record **belongs
to** a person when it refers to them directly: a todo through its
`owner_id`. The compiler reads every reference to find them, and the
[report](#the-personal-data-report) shows them for you to review.

A record that refers to two people, such as a message from one user to
another, belongs to both. A record that refers only to another record
belongs to no one: a reply someone writes on another user's todo refers
to its author and to the todo, not to the todo's owner, so it belongs to
its author alone.

Erasure still reaches further than a person's own records, through what
it deletes ([Erasure](#erasure)). Here a user is a person, a todo belongs
to its owner, and an attachment goes with its todo. The attachment's
caption is personal data, and erasing the user deletes it:

```jadpo check project=person-records
type Caption = Text {
    max_length: 200
}

entity User {
    id: Uuid
    email: Email {
        unique: true
        personal: PersonalData.contact
    }

    person: true
}

entity Todo {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.restricted
        erase: Erasure.deleted
    }
    title: Caption
}

entity Attachment {
    id: Uuid
    todo_id: Todo.id {
        on_delete: OnDelete.cascade
    }
    decline data.personal_unread: "Read by code this example leaves out"
    caption: Caption {
        personal: PersonalData.identifying
    }
}
```

`person:` takes only `true`; an entity that isn't a person leaves the
line out. A field may still be called `person`.

## Looking up one person by email
<!-- topic: looking-up-one-person-by-email -->

People find each other by email: a workspace's owner adds a colleague
by the address of their account. A person's address is theirs, and a
query may filter on a field only when everyone who may run it may read
the field ([What else shows a field](09-policy.md#what-else-shows-a-field)).
So an action finds one person by an exact address with a lookup, behind
its own permission check:

```jadpo check project=lookup-by-email
principal {
    user: {
        subject: Member.handle
    }
}

authentication {
    api_token: {}
}

policy {
    actions: {
        has_account: [Access.authenticated]
    }
}

type Handle = Text {
    max_length: 40
}

type AddressStanding = Enum {
    account_held
    no_account
}

entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [id]
    }
}

/// Whether an address has an account.
action has_account(email: Member.email) -> AddressStanding {
    match Member.lookup(email: email) {
        none -> {
            return AddressStanding.no_account
        }
        some -> {
            return AddressStanding.account_held
        }
    }
}
```

`<Entity>.lookup(<field>: address)` gives the one record whose field is
exactly `address`, as the field keeps it, or `none`.

- The field is `unique: true`, built on `Email`, on an entity every
  tenant shares ([`data.lookup_not_unique`](../errors/data.lookup_not_unique.md),
  [`data.lookup_not_email`](../errors/data.lookup_not_email.md)). There
  is no partial match, no list and no ordering by it, so a lookup can't
  walk the table.
- Only an action calls it ([`type.lookup_context`](../errors/type.lookup_context.md)),
  and the action is listed under root `policy { actions: }` with a line
  other than `Access.public`: that line is the lookup's permission check,
  in place of the entity's `read:`, checked as the action starts
  ([`policy.lookup_unchecked`](../errors/policy.lookup_unchecked.md)).
- The found record's `id` always comes back. Its other fields reach a
  caller only where the entity's `read:`, and the field's own, let in
  everyone the line lets in, proved as any output is
  ([Outputs](09-policy.md#outputs)). Here a member's `handle` stays
  their own.
- A record its lifecycle hides isn't found, and a narrowed token never
  looks anyone up.

A line naming a role held in a record, such as `WorkspaceRole.owner`, is
checked as the action starts in the record whose `id` the action is
given as its one parameter of that type. So an owner adds a colleague to
their workspace by email, and anyone else, an owner of another workspace
too, is refused with `not_permitted` before the lookup runs, whatever
the address:

```jadpo fragment
// policy.jadpo: desk.add_member_by_email: [WorkspaceRole.owner]
action add_member_by_email(workspace_id: Workspace.id, input: NewMemberByEmail) fails NoOneByThatEmail, AlreadyMember, WorkspaceNotFound -> MemberView {
    match User.lookup(email: input.email) {
        none -> {
            reject NoOneByThatEmail {}
        }
        some(person) -> {
            var member: Membership = attempt Membership.create {
                set: {
                    workspace_id: workspace_id
                    user_id: person.id
                    role: input.role
                }
                ...
            }
            ...
        }
    }
}
```

## Erasure
<!-- topic: erasure -->

Erasing a person is a generated operation, `User.erase(user_id)`. You call
it from an action you write, for example behind a "delete my account"
route or in a support tool. It erases the person's record and decides what
happens to every record that belongs to them.

What happens to each of those records follows from the `on_delete:`
setting of the [reference](05-data.md#references-and-on_delete) that
links it to the person, so most references need nothing more:

- `OnDelete.cascade` means the record is deleted (`Erasure.deleted`).
- `OnDelete.cleared` means the record is kept and anonymised
  (`Erasure.anonymised`).
- `OnDelete.restricted` must say what erasure does, with `erase:`.

A restricted reference must say, because "a user with todos can't be
deleted" is the right rule for a mistaken click, but not for a person's
legal request to be forgotten. Most apps write one or two `erase:` lines,
and the compiler refuses an erasure it can't complete.

| `erase:` on a reference to a person | What happens to the record | Needs |
|---|---|---|
| `Erasure.deleted` | Deleted, with everything that cascades from it | |
| `Erasure.anonymised` | Kept; the reference is cleared, and every marked field once no other person the record belongs to remains | the reference and marked fields nullable |
| `Erasure.retained` | Kept as it is until its own retention ends; only the reference is cleared | the reference nullable, and `retention:` on the entity |

A marked field is one with a `personal:` setting, which says it holds
personal data, or one typed `Email`, `EmailWithName`, `PhoneNumber`,
`PersonName`, `GivenName`, `FamilyName` or `PostalAddress`, which holds it
without saying so
([Contact details and names need no mark](#contact-details-and-names-need-no-mark)). A
record that belongs to someone else too keeps its marked fields until
the last of its people is erased
([Records that belong to several people](#records-that-belong-to-several-people)). A
nullable field is one whose type ends in `?`, so it can hold no value
([Values that may be missing](02-values-and-types.md#values-that-may-be-missing)).

Erasure follows the references from every record it deletes, however
deep, so a reference to one of the person's todos decides what erasure
does to its record in the same way. A record erasure keeps stays with
whatever refers to it, as it does when an ordinary delete clears a
reference. Everything in the person's store goes in one statement, so an
erasure is never left half done there, and each other store follows
([Records in another store](#records-in-another-store)).

### Deleting the person's records: `Erasure.deleted`

Use it for records that are only the person's, such as their todos.
Here `Todo`'s reference to its owner is restricted, so ordinary code can't
delete a user who still has todos, but erasing the owner deletes their
todos:

```jadpo check project=erasure file=app.jadpo hidden
use accounts/entities { User }

application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        erasures: {
            driver: Driver.postgres
        }
    }
    schedules: {
        store: main
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
}

principal {
    user: {
        subject: User.email
    }
}

authentication {
    api_token: {}
}
```

```jadpo check project=erasure file=config.jadpo hidden
config {
    invoice_retention: Duration {
        default: 2192d
    }
}
```

```jadpo check project=erasure file=domains/accounts/entities/user.jadpo hidden
/// Someone with an account, who may erase only themselves.
entity User {
    id: Uuid
    email: Email {
        unique: true
        personal: PersonalData.contact
    }

    policy: {
        create: [Access.public]
        read: [id]
        delete: [id]
    }

    person: true
}
```

```jadpo check project=erasure file=domains/accounts/types/todo_title.jadpo hidden
/// What a todo says.
type TodoTitle = Text {
    max_length: 200
}
```

```jadpo check project=erasure file=domains/accounts/types/billing_name.jadpo hidden
/// A name as it is billed.
type BillingName = Text {
    max_length: 120
}
```

```jadpo check project=erasure file=domains/accounts/entities/todo.jadpo
// domains/accounts/entities/todo.jadpo
use accounts/entities { User }
use accounts/types { TodoTitle }

/// Something a user means to do, deleted with them.
entity Todo {
    id: Uuid
    owner_id: User.id {
        on_delete: OnDelete.restricted
        erase: Erasure.deleted
    }
    title: TodoTitle

    policy: {
        create: [owner_id]
        read: [owner_id]
    }
}
```

### Keeping a record without the person: `Erasure.retained`

Use it for records the law makes you keep. Invoices are the usual case:
tax law requires them for several years, which GDPR Article 17(3) allows.
The invoice keeps its own copy of the billing name and address, so it no
longer needs the user. Erasing the user clears `customer_id` and keeps the
invoice:

```jadpo check project=erasure file=domains/accounts/entities/invoice.jadpo migrate=initial
// domains/accounts/entities/invoice.jadpo
use accounts/entities { User }
use accounts/types { BillingName }

/// A bill, kept for the tax years without its customer.
entity Invoice {
    id: Uuid
    customer_id: User.id? {
        on_delete: OnDelete.restricted
        erase: Erasure.retained
    }
    billing_name: BillingName {
        personal: PersonalData.identifying
    }
    issued_at: Instant {
        generated: Generated.on_create
    }

    policy: {
        create: [customer_id]
        read: [customer_id]
    }

    retention: {
        after: config.invoice_retention
        since: issued_at
    }
}
```

The invoice is then deleted when its own [retention](#retention) ends,
here `config.invoice_retention` after it was issued (six years in the UK).

A record you keep this way holds its own copy of the details it needs,
as the invoice holds the billing name. It never points at a stub left in
place of the person. It also needs a `retention:` of its own, which says
when it is deleted.

### Erasing someone

An action erases a person by their `id`. Here a signed-in user closes
their own account, which `User`'s `delete: [id]` allows only for
themselves
([Who may erase and export](#who-may-erase-and-export)):

```jadpo check project=erasure file=domains/accounts/actions/close_account.jadpo
// domains/accounts/actions/close_account.jadpo
use accounts/entities { User, UserNotFound }

/// Erases the signed-in user: their todos are deleted, and their
/// invoices kept without them.
action close_account(me: Principal.user) fails UserNotFound -> Unit {
    attempt User.erase(me.id)
}
```

`User.erase` takes no block, since what it does to each record is
written on the references, and nothing can refuse it but policy. A
person who isn't there, or whom the caller may not delete, is the
person's not-found failure, `UserNotFound`. A person a lifecycle hides,
such as one who deleted their account earlier, is erased too.

This test signs a user up, gives them a todo and an invoice, and closes
their account:

```jadpo check project=erasure file=domains/accounts/failures/email_taken.jadpo hidden
/// Someone has that address already.
type EmailTaken = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=erasure file=domains/accounts/actions/sign_up.jadpo hidden
use accounts/entities { User }
use accounts/failures { EmailTaken }

/// Adds a user.
action sign_up(email: User.email) fails EmailTaken -> User {
    return attempt User.create {
        set: {
            email: email
        }
        conflict: {
            User.email: EmailTaken
        }
    }
}
```

```jadpo check project=erasure file=domains/accounts/actions/add_todo.jadpo hidden
use accounts/entities { Todo }

/// Adds a todo.
action add_todo(me: Principal.user, title: Todo.title) -> Todo {
    return Todo.create {
        set: {
            owner_id: me.id
            title: title
        }
    }
}
```

```jadpo check project=erasure file=domains/accounts/actions/bill.jadpo hidden
use accounts/entities { Invoice }

/// Issues an invoice.
action bill(me: Principal.user, billing_name: Invoice.billing_name) -> Invoice {
    return Invoice.create {
        set: {
            customer_id: me.id
            billing_name: billing_name
        }
    }
}
```

```jadpo check project=erasure file=domains/accounts/actions/close_account.test.jadpo
// domains/accounts/actions/close_account.test.jadpo
use accounts/entities { Invoice, Todo, TodoNotFound, User, UserNotFound }
use accounts/actions { add_todo, bill, sign_up }

test "closing an account deletes the todos and keeps the invoices" {
    var ada: User = attempt sign_up("ada@example.com")
    var me: Principal.user = Principal.user(ada)
    var todo: Todo = add_todo(me, "Buy milk")
    var invoice: Invoice = bill(me, "Ada Lovelace")
    attempt close_account(me)
    assert User.get(ada.id) fails UserNotFound
    assert Todo.get(todo.id) fails TodoNotFound
    var still_billed: Invoice = attempt Invoice.get(invoice.id)
    assert still_billed.customer_id == none
    assert still_billed.billing_name == "Ada Lovelace"
}
```

### Records that belong to several people

A record can belong to more than one person: a postcard from one user
to another belongs to both. Erasing one person never clears another
person's data. Erasing either user clears only their own reference, and
the postcard keeps its marked fields while the other remains; they are
cleared when the last of them is erased.

The people a record belongs to are those it refers to directly. A reply
someone writes on another user's todo belongs to its author alone, so
erasing the todo's owner clears only the reply's `todo_id`, and erasing
its author clears its marked fields too. A record kept that refers to no
person at all has no one left, so it loses its marked fields when
erasure deletes what it refers to.

Another person's own record is never anonymised: a user whose
`invited_by_id` refers to the person erased keeps their own fields, and
only the reference is cleared.

```jadpo check project=erasure file=domains/accounts/types/card_text.jadpo hidden
/// What a postcard says.
type CardText = Text {
    max_length: 500
}
```

```jadpo check project=erasure file=domains/accounts/types/signed_name.jadpo hidden
/// The name a postcard is signed with.
type SignedName = Text {
    max_length: 80
}
```

```jadpo check project=erasure file=domains/accounts/entities/postcard.jadpo migrate=postcards
// domains/accounts/entities/postcard.jadpo
use accounts/entities { User }
use accounts/types { CardText, SignedName }

/// A postcard one user sends another, which belongs to both of them.
entity Postcard {
    id: Uuid
    sender_id: User.id? {
        on_delete: OnDelete.cleared
    }
    recipient_id: User.id? {
        on_delete: OnDelete.cleared
    }
    body: CardText
    signed_as: SignedName? {
        personal: PersonalData.identifying
    }

    policy: {
        create: [sender_id]
        read: [sender_id, recipient_id]
    }
}
```

```jadpo check project=erasure file=domains/accounts/actions/write_postcard.jadpo hidden
use accounts/entities { Postcard, User }

/// Sends a postcard.
action write_postcard(
    me: Principal.user,
    to: User,
    body: Postcard.body,
    signed_as: Postcard.signed_as
) -> Postcard {
    return Postcard.create {
        set: {
            sender_id: me.id
            recipient_id: to.id
            body: body
            signed_as: signed_as
        }
    }
}
```

```jadpo check project=erasure file=domains/accounts/actions/write_postcard.test.jadpo
// domains/accounts/actions/write_postcard.test.jadpo
use accounts/entities { Postcard, User }
use accounts/actions { close_account, sign_up }

test "a postcard keeps its signature until both its users are erased" {
    var ada: User = attempt sign_up("ada@example.com")
    var bob: User = attempt sign_up("bob@example.com")
    var card: Postcard = write_postcard(Principal.user(ada), bob, "See you on Tuesday", "Ada")
    attempt close_account(Principal.user(ada))
    var after_ada: Postcard = attempt Postcard.get(card.id)
    assert after_ada.sender_id == none
    assert after_ada.signed_as == "Ada"
    attempt close_account(Principal.user(bob))
    var after_both: Postcard = attempt Postcard.get(card.id)
    assert after_both.signed_as == none
    assert after_both.body == "See you on Tuesday"
}
```

A reply shows the difference:

```jadpo check project=erasure file=domains/accounts/entities/reply.jadpo migrate=replies
// domains/accounts/entities/reply.jadpo
use accounts/entities { Todo, User }
use accounts/types { CardText, SignedName }

/// What someone writes on a todo, which belongs to whoever wrote it.
entity Reply {
    id: Uuid
    todo_id: Todo.id? {
        on_delete: OnDelete.cleared
    }
    author_id: User.id? {
        on_delete: OnDelete.cleared
    }
    body: CardText
    signed_as: SignedName? {
        personal: PersonalData.identifying
    }

    policy: {
        create: [author_id]
        read: [author_id]
    }
}
```

```jadpo check project=erasure file=domains/accounts/actions/write_reply.jadpo hidden
use accounts/entities { Reply, Todo }

/// Writes on a todo.
action write_reply(
    me: Principal.user,
    todo: Todo,
    body: Reply.body,
    signed_as: Reply.signed_as
) -> Reply {
    return Reply.create {
        set: {
            todo_id: todo.id
            author_id: me.id
            body: body
            signed_as: signed_as
        }
    }
}
```

```jadpo check project=erasure file=domains/accounts/actions/write_reply.test.jadpo
// domains/accounts/actions/write_reply.test.jadpo
use accounts/entities { Reply, Todo, User }
use accounts/actions { add_todo, close_account, sign_up }

test "a reply's signature goes with its author, not the todo's owner" {
    var ada: User = attempt sign_up("ada@example.com")
    var bob: User = attempt sign_up("bob@example.com")
    var todo: Todo = add_todo(Principal.user(ada), "Buy milk")
    var reply: Reply = write_reply(Principal.user(bob), todo, "Which kind?", "Bob")
    attempt close_account(Principal.user(ada))
    var after_owner: Reply = attempt Reply.get(reply.id)
    assert after_owner.todo_id == none
    assert after_owner.signed_as == "Bob"
    attempt close_account(Principal.user(bob))
    var after_author: Reply = attempt Reply.get(reply.id)
    assert after_author.signed_as == none
    assert after_author.body == "Which kind?"
}
```

### The person's own record

The person's own record is erased field by field, because it can't always
go: an insurer, for example, must keep policy records for at least five
years.

- Where nothing must be kept, the record is deleted.
- Otherwise a field that says `erase: Erasure.retained` stays, and so does
  every field not marked `personal:`. Every other marked field is cleared.

Here erasing a customer clears their name and keeps their policy number
until their retention ends:

```jadpo check project=kept-record file=app.jadpo hidden
use cover/entities { Customer }

application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        erasures: {
            driver: Driver.postgres
        }
    }
    schedules: {
        store: main
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
}

principal {
    user: {
        subject: Customer.handle
    }
}

authentication {
    api_token: {}
}
```

```jadpo check project=kept-record file=config.jadpo hidden
config {
    policy_retention: Duration {
        default: 1826d
    }
}
```

```jadpo check project=kept-record file=domains/cover/types/policy_number.jadpo hidden
/// A policy's number.
type PolicyNumber = Text {
    max_length: 20
}
```

```jadpo check project=kept-record file=domains/cover/types/customer_name.jadpo hidden
/// What someone is called.
type CustomerName = Text {
    max_length: 120
}
```

```jadpo check project=kept-record file=domains/cover/types/account_handle.jadpo hidden
/// What someone signs in with, which says nothing about them.
type AccountHandle = Text {
    max_length: 40
}
```

```jadpo check project=kept-record file=domains/cover/entities/customer.jadpo
// domains/cover/entities/customer.jadpo
use cover/types { AccountHandle, CustomerName, PolicyNumber }

/// Someone with a policy, part of whose record the law makes us keep.
entity Customer {
    id: Uuid
    handle: AccountHandle {
        unique: true
    }
    customer_name: CustomerName? {
        personal: PersonalData.identifying
    }
    policy_number: PolicyNumber {
        personal: PersonalData.identifying
        erase: Erasure.retained
    }
    policy_ended_at: Instant?

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [id]
    }

    person: true

    retention: {
        after: config.policy_retention
        since: policy_ended_at
    }
}
```

- A field that stays is marked `personal:`, since an unmarked field stays
  anyway ([`data.erase_own_field`](../errors/data.erase_own_field.md)).
- No reference of theirs deletes them with another entity's records, since
  what the law keeps doesn't depend on who else is erased
  ([`data.erase_own_field`](../errors/data.erase_own_field.md)). Their
  references to records erasure deletes are cleared.
- The entity needs a `retention:`, or what stays would stay for ever
  ([`data.erase_retention_required`](../errors/data.erase_retention_required.md)).
  It applies to every record, erased or not, so count from something like
  the end of the policy: a record whose `since:` field is `none` isn't
  counted, and a customer whose policy hasn't ended stays. When the time
  is up, the [purge schedule](12-jobs-and-events.md#the-purge-schedule)
  deletes the rest.
- Every marked field that doesn't stay can be `none`
  ([`data.erase_field_required`](../errors/data.erase_field_required.md)).
  What someone [signs in with](08-identity.md) must always have a value,
  so it stays too, or holds nothing personal, as `handle` does here.
- A column [retired](05-data.md#removing-data) on a record whose marked
  fields erasure clears is cleared with them, since nothing says any more
  whether it held personal data. A sealed field
  ([Encrypted fields](#encrypted-fields)) is treated like any other.

A record kept this way is hidden, as a [lifecycle](05-data.md#lifecycle)
hides one. No query, `get` or include finds it, and no update, delete or
transition reaches it, so the person receives nothing. Their sessions, API
tokens, service keys, passkeys and sign-in links go with the erasure, and
they can't sign in again, however they try: every way in looks them up, and
finds no one. Erasing them again finds them and changes nothing.

### Reading what is kept: `include_erased:`

A query that serves the reason the record was kept says so, with
`include_erased: true`. It finds erased people as well as everyone else.
It may read nothing but their `id` and the fields that say `erase:
Erasure.retained`, in its result, its conditions and its order, and it
brings no other records with it
([`query.include_erased_reads`](../errors/query.include_erased_reads.md)).
The personal-data report lists every such query.

```jadpo check project=kept-record file=domains/cover/types/kept_policy.jadpo
// domains/cover/types/kept_policy.jadpo
use cover/entities { Customer }

/// What the law makes us keep of a customer.
type KeptPolicy = Output {
    pick: [Customer.id, Customer.policy_number]
}
```

```jadpo check project=kept-record file=domains/cover/queries/kept_policies.jadpo
// domains/cover/queries/kept_policies.jadpo
use cover/entities { Customer }
use cover/types { KeptPolicy }

/// Whoever holds a policy number, erased or not, for a regulator's audit.
query kept_policies(number: Customer.policy_number) -> List<KeptPolicy> {
    from: Customer
    where: Customer.policy_number == number
    order: [Customer.id asc]
    limit: 10
    include_erased: true
}
```

On an entity that keeps nothing of an erased person there is nothing for
it to find, so it is refused
([`query.include_erased_unused`](../errors/query.include_erased_unused.md)).

```jadpo check project=kept-record file=domains/cover/failures/handle_taken.jadpo hidden
/// Someone signs in with that already.
type HandleTaken = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=kept-record file=domains/cover/actions/take_out_policy.jadpo hidden
use cover/entities { Customer }
use cover/failures { HandleTaken }

/// Takes out a policy.
action take_out_policy(
    handle: Customer.handle,
    customer_name: Customer.customer_name,
    number: Customer.policy_number
) fails HandleTaken -> Customer {
    return attempt Customer.create {
        set: {
            handle: handle
            customer_name: customer_name
            policy_number: number
            policy_ended_at: none
        }
        conflict: {
            Customer.handle: HandleTaken
        }
    }
}
```

```jadpo check project=kept-record file=domains/cover/actions/close_account.jadpo hidden migrate=initial
use cover/entities { Customer, CustomerNotFound }

/// Erases the signed-in customer.
action close_account(me: Principal.user) fails CustomerNotFound -> Unit {
    attempt Customer.erase(me.id)
}
```

```jadpo check project=kept-record file=domains/cover/actions/close_account.test.jadpo
// domains/cover/actions/close_account.test.jadpo
use cover/entities { Customer, CustomerNotFound }
use cover/actions { take_out_policy }
use cover/queries { kept_policies }

test "closing an account hides the customer and keeps the policy number" {
    var ada: Customer = attempt take_out_policy("ada", "Ada Lovelace", "P-100")
    attempt close_account(Principal.user(ada))
    assert Customer.get(ada.id) fails CustomerNotFound
    assert list.map(kept_policies("P-100"), kept -> kept.policy_number) == ["P-100"]
}
```

### Legal holds and restricted use

A legal hold, which stops a person's data being erased while a case is
open, is application data that you write. An action checks a hold flag and
refuses with its own failure before it calls `User.erase`. Restricting use
of someone's data while a complaint is open (Article 18) works the same
way.

## After the person's own commit
<!-- topic: erasure-after-the-commit -->

Erasing a person is one transaction in their store. Everything else an erasure
reaches follows it, and what it doesn't rewrite is kept erased.

### Records in another store

An action can write to only one store, so records your app keeps in another
store are erased straight after the person's own commit, by an event
[subscriber](12-jobs-and-events.md#subscribers) that Jadpo generates, named
`erasure in archive` here. Such a record refers to the person with a
reference that says `erase:` and has no `on_delete:`, and `erase:` means what
it means on any reference:

```jadpo check project=other-stores file=app.jadpo
// app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
        }
        archive: {
            driver: Driver.postgres
        }
        erasures: {
            driver: Driver.postgres
        }
    }
    privacy: {
        erasure_log: {
            store: erasures
        }
    }
}
```

```jadpo check project=other-stores file=domains/club/types/ticket_title.jadpo hidden
/// What a ticket says.
type TicketTitle = Text {
    max_length: 200
}
```

```jadpo check project=other-stores file=domains/club/entities/member.jadpo hidden
/// Someone in the club.
entity Member {
    id: Uuid
    email: Email {
        unique: true
        personal: PersonalData.contact
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
        delete: [Access.public]
    }

    person: true
}
```

```jadpo check project=other-stores file=domains/club/entities/old_ticket.jadpo migrate=initial
// domains/club/entities/old_ticket.jadpo
use club/entities { Member }
use club/types { TicketTitle }

/// A ticket from years ago, deleted with whoever raised it.
entity OldTicket {
    id: Uuid
    owner_id: Member.id {
        erase: Erasure.deleted
    }
    title: TicketTitle

    store: archive

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

- **It isn't a foreign key,** since no database holds one across stores, so
  nothing checks what it names when a record is written. It is indexed like
  any reference, since erasure finds its records by it.
- **Nothing reads through it.** A query is one statement, which reads one
  database, so an include can't follow it, and neither can a membership's
  `member:`.
- **Only erasure applies it.** Anything else that would delete the person
  would leave a record holding an `id` no record has, out of reach of any
  erasure, so it is refused: a hard `delete` of them, a `retention:` or a
  `purge:`, on their entity or through a cascade
  ([`data.person_removal_across_stores`](../errors/data.person_removal_across_stores.md)).
  A lifecycle's `delete` only hides them, and erasure still finds them. So a
  person whose own record stays until its retention ends can't be referred
  to from another store.
- **Each store's share is one statement.** Records there it deletes, however
  deep, and those it keeps, go as they would in the person's own store. A
  person it deletes there is erased in their own right, with their own
  [`PersonErased`](#who-was-erased-personerased) and their own entry in the
  log, so a record in a third store that refers to them is reached from
  there.
- **Any other reference across stores,** with an `on_delete:` or to an entity
  that isn't a person, is
  [`data.reference_across_stores`](../errors/data.reference_across_stores.md).

A store that can't do its share yet doesn't undo the erasure. The delivery
stays in the person's store, tried again for a month, and
[`jadpo deliveries`](12-jobs-and-events.md#what-an-operator-sees) shows it with
why. Past that it is `failed`, and stays for an operator, whose retry finishes
it. The next start's replay applies it too ([What erasure doesn't
rewrite](#what-erasure-doesnt-rewrite)), once the person's entry is in the log.

This test closes an account and looks in the archive:

```jadpo check project=other-stores file=domains/club/actions/close_account.jadpo
// domains/club/actions/close_account.jadpo
use club/entities { Member, MemberNotFound }

/// Erases a member, here and in the archive.
action close_account(member: Member.id) fails MemberNotFound -> Unit {
    attempt Member.erase(member)
}
```

```jadpo check project=other-stores file=domains/club/failures/email_taken.jadpo hidden
/// Someone has that address already.
type EmailTaken = Failure {
    kind: FailureKind.conflict
}
```

```jadpo check project=other-stores file=domains/club/actions/enrol.jadpo hidden
use club/entities { Member }
use club/failures { EmailTaken }

/// Adds a member.
action enrol(email: Member.email) fails EmailTaken -> Member {
    return attempt Member.create {
        set: {
            email: email
        }
        conflict: {
            Member.email: EmailTaken
        }
    }
}
```

```jadpo check project=other-stores file=domains/club/actions/file_ticket.jadpo hidden
use club/entities { Member, OldTicket }

/// Files a ticket in the archive.
action file_ticket(member: Member, title: OldTicket.title) -> OldTicket {
    return OldTicket.create {
        set: {
            owner_id: member.id
            title: title
        }
    }
}
```

```jadpo check project=other-stores file=domains/club/actions/close_account.test.jadpo
// domains/club/actions/close_account.test.jadpo
use club/entities { Member, MemberNotFound, OldTicket, OldTicketNotFound }
use club/actions { enrol, file_ticket }

test "closing an account reaches the archive" {
    var ada: Member = attempt enrol("ada@example.com")
    var old_ticket: OldTicket = file_ticket(ada, "The heating")
    attempt close_account(ada.id)
    assert Member.get(ada.id) fails MemberNotFound
    assert OldTicket.get(old_ticket.id) fails OldTicketNotFound
}
```

### Who was erased: `PersonErased`

An erasure emits a `PersonErased` event for each person it erases, in its
transaction: `entity`, the person entity's name, `id`, their `id`, and
`erased_at`, when they were erased, and nothing personal. It travels through
the outbox like any event
([Delivery: at least once, safe to repeat](12-jobs-and-events.md#delivery-at-least-once-safe-to-repeat)).
Subscribe to it to reach anything Jadpo can't, such as a CRM your app calls
through its own integration:

```jadpo check project=other-stores file=domains/club/entities/farewell.jadpo
// domains/club/entities/farewell.jadpo
/// A note that someone has gone, kept without saying who they were.
entity Farewell {
    id: Uuid
    departed: Uuid
    at: Instant

    policy: {
        create: [Access.system]
        read: [Access.public]
    }
}
```

```jadpo check project=other-stores file=domains/club/actions/note_farewell.jadpo
// domains/club/actions/note_farewell.jadpo
use club/entities { Farewell }

/// Notes that someone has gone.
action note_farewell(event: PersonErased) -> Farewell {
    return Farewell.create {
        set: {
            departed: event.id
            at: event.erased_at
        }
    }
}
```

```jadpo check project=other-stores file=domains/club/subscribers/say_farewell.jadpo migrate=farewells
// domains/club/subscribers/say_farewell.jadpo
use club/actions { note_farewell }

/// Notes each person erased.
subscriber say_farewell {
    on: PersonErased
    run: note_farewell(event)
}
```

A subscriber to it in an app with no person is
[`subscriber.event_invalid`](../errors/subscriber.event_invalid.md).

### What erasure reaches

- **Every store and cache.** The main store's records go in one
  transaction, and once it commits every entry every cache holds is
  deleted, before the response goes ([Caches](05-data.md#caches)). Records
  in another store follow straight after
  ([Records in another store](#records-in-another-store)), each store's
  share clearing the caches again as it commits.
- **No rule stands in its way.** A rule across an entity's fields may
  not read a field erasure or retention clears
  (`data.rule_erased_field`), so the records erasure keeps never break
  one ([Rules across an entity's fields](05-data.md#rules-across-an-entitys-fields)).
- **Records with a lifecycle** are removed outright, not soft-deleted.
  Your own code can't do that, but erasure, like purge, is an operation
  the compiler generates, so it can
  ([Lifecycle](05-data.md#lifecycle)).
- **Files** attached to erased records are deleted with them
  ([Files](16-built-in-services.md#files)).
- **History.** An audited record erasure deletes takes its history with
  it, in the same statement, and one it keeps keeps its history with
  `<erased>` in place of each value that was the person's
  ([Erasure and the records it keeps](16-built-in-services.md#erasure-and-the-records-it-keeps)).
- **Feature flags.** Their `id` leaves `jadpo_flags` and
  `jadpo_flag_changes`, where a flag named them, with the erasure or
  straight after it when the flags are in another store
  ([The log](16-built-in-services.md#the-log)).
- **Unsubscribes from bulk mail** stay. `jadpo_unsubscribes` holds only a
  digest of each address that unsubscribed, never the address, and keeping
  it is what stops an erased person who said no from being mailed again
  ([Bulk mail and personal data](16-built-in-services.md#bulk-mail-and-personal-data)).
- **OAuth grants**, the permissions a person gave your app to act for them
  at a provider, are deleted with the person or record that owns them, by
  an erasure as by any other deletion
  ([OAuth grants](11-integrations.md#oauth-grants)).
  They are revoked at the provider where its package declares how.
- **Other companies.** Data already sent to a provider, such as an email
  or payment provider, is outside your database. Providers that can erase
  are asked to (see "Erasure at providers" below). The
  [personal-data report](#the-personal-data-report) lists every connection that receives a marked field, and whether its
  copy is erased.

### What erasure doesn't rewrite

- **Backups** aren't rewritten. Each erasure leaves an entry in an erasure
  log, holding the person entity's name, the person's `id` and the time
  and nothing else, written after it commits. Your app names where the log
  is kept, in `privacy: { erasure_log: { store: } }`: a store that holds no
  person's records, or a store of files, so restoring a person's database
  can't take the log back with it
  ([`data.erasure_log_store`](../errors/data.erasure_log_store.md)). An app
  that erases someone must name one
  ([`data.erasure_log_required`](../errors/data.erasure_log_required.md)). A
  database named this way needs no entity of its own. A Worker has no disk,
  so it keeps the log in a database or in a `Driver.s3` store of files.
  The runtime replays the log every time it starts, erasing again
  anyone logged who is still there, in each store, so a restored backup is
  erased before the app serves anything. It asks each store about a thousand
  people at a time, and finding nothing changes nothing, however often. A
  log it can't read, or a store it can't work in, keeps the app from serving
  until it can, and a replay that finds someone says so with
  `runtime.erasures_replayed`. An entry stays as long as the log does, since
  a backup older than any entry could still be restored.
  Backups themselves expire on the hosting
  platform's schedule, which the report states. This is what the UK
  regulator, the ICO, calls putting data "beyond use".
- **There are no per-person encryption keys**, so erasure never works by
  deleting a person's key ("crypto-shredding").
- **Logs** aren't rewritten either. They hold identifiers and hashes,
  never marked values, and expire on their own retention.

### What a backup service reads

A backup service outside your app, one that keeps copies of your
databases, needs the erasure log too: it says who the service's older
copies still hold, and the service's own copy of it outlasts losing the
store the log is kept in. The service reads the log with a credential of
its own, which reads that log and nothing else: no record, no other
setting and no other route. Name it in `erasure_log: { reader: }`:

```jadpo check project=backup-reader file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.main_url
        }
        erasures: {
            driver: Driver.postgres
            url: config.erasures_url
        }
    }
    privacy: {
        erasure_log: {
            store: erasures
            reader: config.erasure_log_reader
        }
    }
}
```

```jadpo check project=backup-reader file=config.jadpo
config {
    erasure_log_reader: SigningKey
    erasures_url: PostgresUrl
    main_url: PostgresUrl
}
```

```jadpo check project=backup-reader file=domains/club/entities/member.jadpo hidden migrate=initial
/// Someone in the club.
entity Member {
    id: Uuid
    decline data.personal_unread: "Read by code this example leaves out"
    email: Email {
        personal: PersonalData.contact
    }

    person: true
}
```

`reader:` reads a `SigningKey` setting: secret, at least 32 characters,
and rotated as any signing key is, through `ERASURE_LOG_READER_PREVIOUS`
([Signing keys](10-configuration-and-time.md#signing-keys)). Give it to
the backup service and nothing else. It signs no one in and is no
principal, so policy can't grant it anything, and nothing else in your app
may read the same setting, since a key that also signed sessions would let
the service sign in as anyone
([`data.erasure_log_reader_invalid`](../errors/data.erasure_log_reader_invalid.md)).

The service asks for the log a page at a time, sending the key as
`Authorization: Bearer <key>`:

| Request | Answers |
|---|---|
| `GET /privacy/erasure-log` | `200` with the log's first page |
| `GET /privacy/erasure-log?after=<next>` | `200` with the page after the one whose `next` it was |

```json
{
  "entries": [
    {
      "entity": "Member",
      "erased_at": "2026-11-29T10:15:00Z",
      "id": "0190f4c2-6a8b-7c3d-9e1f-2a4b6c8d0e1f"
    }
  ],
  "next": "Member/0190f4c2-6a8b-7c3d-9e1f-2a4b6c8d0e1f"
}
```

Each entry holds what the replay reads and nothing more: the person
entity's name as it was born, so a rename keeps its entries, the person's
`id` and when they were erased. A page holds at most 100 entries, in the
log's own order, by entity and then `id`, and the last page's `next` is
`null`. Entries are only ever added, so reading the log from its start
again finds every entry it held before, and any new one. The path is
`/privacy/erasure-log` unless `privacy: { path: }` moves the privacy
routes, and with no `reader:` it isn't served at all. Like the health
checks, it is outside every API, its OpenAPI document and its record, and
a route of your own at that path is
[`route.path_overlap`](../errors/route.path_overlap.md). It answers `GET`,
and `HEAD` and `OPTIONS` as every path does; a failure is in the usual
envelope:

- `401 authentication_required`: no key, or one that isn't the reader's;
- `422 invalid_input`: an `after` that is no page's `next`;
- `429 rate_limited`: the address has used its allowance, counted before
  the key is checked, as a webhook's is;
- `503 unavailable`: the log can't be read just now.

### What a restore needs

A restore needs keys a backup must never hold: the field encryption key,
which opens what the backup holds sealed
([Encrypted fields](#encrypted-fields)), and the settings of the store the
log is kept in, so the replay can read it. Keep them in your secret store,
such as the platform's secret manager or Wrangler's secrets, never beside
the backups, and give the backup service only its reader's key. A stolen
backup then holds sealed bytes that nothing it came with opens, and the app
a restore starts reads the log from its own store and erases everyone in
it again.

A restore is given its keys as any start is. A backup's sealed values were
sealed with the key that was current when it was taken: give that key as
`FIELD_ENCRYPTION_KEY` if it still is, and otherwise as
`FIELD_ENCRYPTION_KEY_PREVIOUS` beside the current one, so the re-seal
moves its rows on ([Rotating the key](#rotating-the-key)). A restore that
lacks a key doesn't serve:

- **A sealed value no key it was given opens.** Before it serves, the app
  looks at the first and last thousand values of each sealed field by
  `id`, among which are a restored backup's own, and if one was sealed with
  a key it wasn't given it stops, naming the field and
  `FIELD_ENCRYPTION_KEY_PREVIOUS`, never a key: `runtime.startup_failed`
  with the problem `field_key_missing` natively and on a Worker, at each
  isolate's first request, and an error on `jadpo dev`. `jadpo config
  rotation` counts every row.
- **A log it can't read.** The replay can't finish, so the app doesn't
  serve until it can (see above).

## Erasure at providers
<!-- topic: erasure-at-providers -->

When your app sends a person's data to another company, such as a payment
provider, erasing the person also asks that provider to erase them. Two
declarations make that work. The provider's package declares, in its
`provider.jadpo`, which call erases a person and what it takes. Your app's
connection names the field that holds the person's key at that provider:

```jadpo fragment
// packages/stripe/v2024_06_20/provider.jadpo
provider {
    ...
    erasure: {
        call: customers.delete
        by: CustomerId
    }
}

// app.jadpo
stripe: {
    package: Stripe.v2024_06_20
    domains: [payments]
    credential: config.stripe_secret_key
    erasure: {
        key: User.stripe_customer_id
    }
}
```

The [`PersonErased`](#who-was-erased-personerased) event holds nothing
personal besides the keys below. The `erasure:` is a declaration on the
package, not part of
any [capability](11-integrations.md#capabilities), so Stripe and Postmark
are erased the same way.

- **Your app first, then the providers.** When `User.erase` runs, Jadpo
  copies each connection's key, here `stripe_customer_id`, into the
  erasure event. It then erases the person in one transaction, as above.
  After that commits, a generated subscriber calls each provider's erasure
  operation, retried until the provider confirms. So a provider never
  holds the only record of someone your app still has.
- **The completion email waits for every provider.** The
  erasure-completed email, one of the
  [built-in emails](16-built-in-services.md#built-in-emails), goes only
  once every provider has confirmed. A delivery that gives up is parked
  for an operator and shown in
  [`jadpo deliveries`](12-jobs-and-events.md#what-an-operator-sees), and in
  the privacy request's state, `stalled`, and
  [`jadpo privacy requests`](14-tooling.md#jadpo-privacy). It is never left
  quietly incomplete. A provider that answers that it
  doesn't know the person has confirmed, as a retry after a lost answer
  finds them gone, and a person with no key at a provider isn't asked about
  there.
- **A copied key that is itself personal data**, such as an email address
  used as the provider's key, stays only in the outbox until it is
  delivered, read only by the generated subscriber, never by one of yours:
  each key leaves the outbox as its provider confirms. The personal-data
  report lists it there. A key can't be an
  [encrypted](#encrypted-fields) field, since the statement that erases the
  person copies it from their record
  ([`data.encrypted_field_used`](../errors/data.encrypted_field_used.md)).
- **A connection that receives personal data but can't erase it** is a
  compile error. That is a connection whose package declares no
  `erasure:`, or which names no key, or reached with a driver rather than a
  package; or one whose key is on one person entity while it also receives
  the data of another. An
  [acceptance](18-records-and-manifest.md#acceptances), a committed file
  in which a person states why the data stays there (tax records at an
  accounting provider, say), allows it, and the report lists the
  connection and the reason:

  ```jadpo fragment
  /// Acme Books must keep invoices for seven years for tax.
  acceptance {
      changes: {
          accounting: ErasureNotPossible.data_stays
      }
  }
  ```

  It holds for as long as the connection keeps data, so a project that
  already sends some needs it as soon as a change is judged, and later
  changes need no other. Taking it away takes away what it allowed. It
  covers the connection: a new field sent there later needs no other
  acceptance, and shows in the approval review's difference of the report.
  A store of files on the server's own disk is no other company, so it
  needs none: a file goes with the records that hold it.

  Until a commit holds the project, `jadpo check` says it as a notice
  that names the acceptance, so whoever reads it knows what to ask for:

  ```text
  1 decision about the app as it stands
    connection `accounting` keeps `Invoice.customer_email` after a person is erased: it is reached with a driver, so it has no package to declare `erasure:`. An acceptance listing `accounting: ErasureNotPossible.data_stays` allows it (refused from the next change)
      app.jadpo:4
  ```
- **The declarations are checked**, since each lets a connection off that
  acceptance. `call:` is an operation of the package that changes something
  and takes only the key: one field of its input of the type `by:` names,
  any other optional
  ([`package.provider_invalid`](../errors/package.provider_invalid.md)).
  `key:` is a field of a `person: true` entity, of that type
  ([`connection.value_invalid`](../errors/connection.value_invalid.md)).
- **Anything else** your app sends data to, such as a CRM it calls
  through its own integration, can be erased by your own
  [`PersonErased`](#who-was-erased-personerased) subscribers.

## Export
<!-- topic: personal-data-export (was export) -->

`User.export(user_id)` returns everything held about the person: their
record, every record that belongs to them and the records erasure deletes
with those, as JSON, one list per entity, with the same field names as the
API. You write nothing for it
beyond calling it:

```jadpo fragment
// domains/accounts/actions/export_my_data.jadpo
/// Gives the signed-in user a copy of everything held about them.
/// The route passes the caller in: `run: export_my_data(current_principal.id)`.
action export_my_data(user_id: User.id) -> PersonalDataExport {
    return User.export(user_id)
}
```

The export covers both the right of access and the right to take your
data elsewhere ("portability", Article 20). Credentials, such as token
hashes, are left out. It also says how long each kind of data is kept and
which companies receive it, taken from the report, because Article 15
asks for that too.

A `PersonalDataExport` holds two things. `json` is the whole export as one
JSON document, and `records` is how many records it holds:

```json
{
  "entities": {
    "User": [{ "id": "…", "display_name": "Ada" }],
    "Todo": [{ "id": "…", "title": "Buy milk" }]
  },
  "kinds": [
    { "entity": "User", "retention": [], "recipients": ["postmark"] },
    { "entity": "Fine",
      "retention": [{ "field": null, "after": "PT52608H", "since": "issued_at" }],
      "recipients": [] }
  ]
}
```

- **`entities`** has one list for each entity with a record of theirs,
  the person's own first, each record with the API's field names. Fields
  are sent as they are in a response, which leaves out a password's hash,
  a secret value, a key and a sign-in code or token. Hidden records are in
  it, as they are for `erase`, and encrypted fields come out in the clear,
  since they are this person's own.
- **`kinds`** says how long each entity's data is kept, by its
  [retention](#retention) in `retention`, empty when it is kept until
  erased, and which connections it leaves through, in `recipients`.
- **What it reaches** is what [`erase`](#erasure) reaches, in every store:
  the person's record, the records erasure deletes with them, and the
  records kept because they refer to one of those. Another person's own
  record that refers to them isn't in it, even though erasing them clears
  that reference: it is that person's data, not this one's.
- **An export of nothing** is a `records` of `0` and a document holding two
  empty lists, for someone the app holds nothing about, someone already
  erased, or a caller who may not read their record. `export` never fails,
  as an empty page from a [history](16-built-in-services.md#audit-trail)
  doesn't.
- **A `File`** is exported as its
  [signed link](16-built-in-services.md#downloading), valid for five
  minutes, so a link in an export has to be followed as soon as it is made.
  So is one held inside a structured value, however deep: a `List<File>`,
  an object's field or an `ExportSummary`, which holds the file it wrote,
  so no export ever leaves out a file of theirs.

A route doesn't send a `PersonalDataExport` as it is: it isn't an `Output`.
An action reads its `json` into an `Output` of its own, or the generated
routes under [Data requests](#data-requests) deliver it. Every test that
erases a person is checked afterwards: once its deliveries are done, the
person's `export` holds nothing, or the test ends as a fault. A person
entity no test erases gets a test that does, with a record of each kind
of theirs, written by `jadpo test`
([Tests generated for each route](13-testing.md#tests-generated-for-each-route)).

### Who may erase and export

[Policy](09-policy.md) decides who may call `erase` and `export`.
`export` needs read access to the person's record, and `erase` needs
delete access ([Grants](09-policy.md#grants)). Once a caller is allowed,
both reach every record that belongs to the person, as purge does,
because a partial export or erasure is worse than none. A caller without
read access gets an export of nothing, as a history is an empty page for
a record they may not read.

## Retention
<!-- topic: retention -->

Personal data needs an end date: GDPR's storage limitation means you keep
it only as long as you need it. Nothing expires unless you say so: a value
or record without a `retention:` is kept until your code deletes it or the
person is erased. A `retention:` block gives the end date, in the same
`after:` and `since:` shape as a lifecycle's `purge:`
([Lifecycle](05-data.md#lifecycle)): how long to keep it, `after:`,
counted from one of the record's `Instant` fields, `since:`.

### On a field

The value is cleared when its time is up, and the record stays. Use it for
a value you need only for a while, such as the address a visitor signed
up from, kept for 30 days for fraud checks:

```jadpo check project=retention-field
config {
    signup_ip_retention: Duration {
        default: 30d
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
}
```

Once a visitor signed up more than 30 days ago, `signup_ip` becomes
`none`, whether a lifecycle hides the visitor or not. Clearing it is a
change to the record, so its `Generated.on_change` fields take the time
of the run that cleared it. An audited entity's history loses its copies
of the value on the same schedule
([A field with its own retention](16-built-in-services.md#a-field-with-its-own-retention)).

The field must be one that can be `none`: its type ends in `?`
([Values that may be missing](02-values-and-types.md#values-that-may-be-missing)),
or retention could never clear it
([`data.retention_field_required`](../errors/data.retention_field_required.md)).
It can't be a field the entity's [lifecycle](05-data.md#lifecycle) owns
or reads, such as the `deleted_at` its `visible:` tests, because clearing
it would show a deleted record again or undo what a transition set
([`data.retention_lifecycle_field`](../errors/data.retention_lifecycle_field.md)).

### On an event's or an email's field

An event or an email Jadpo keeps holds its fields until every delivery of
it is done, and longer while one waits for an operator. A `retention:` on
one of its fields says how long the value may stay there, in the same
shape, `since:` naming one of the event's or email's own `Instant` fields.
Here the address a visitor arrived from is kept for 30 days:

```jadpo check project=retention-event-field
config {
    arrival_retention: Duration {
        default: 30d
    }
}

/// A visitor arrived, from an address kept for 30 days.
type VisitorArrived = Event {
    ip: IpAddress? {
        retention: {
            after: config.arrival_retention
            since: arrived_at
        }
    }
    arrived_at: Instant
}
```

Once a visitor arrived more than 30 days ago, `ip` is replaced with
`none` in every copy Jadpo keeps of the event: its row in the outbox,
which its deliveries read, and a queue message parked as it
([Queues, through `receiving`](12-jobs-and-events.md#queues-through-receiving)).
The event itself stays, with its other fields and its deliveries, so a
delivery still waiting, or one an operator retries, reads `none`. An
email's field is the same: its outbox row holds the fields its templates
are rendered from, so a send after that time renders `none`
([Email](16-built-in-services.md#email)). As on an entity, the field must
be one that can be `none`
([`data.retention_field_required`](../errors/data.retention_field_required.md)).

`none` is how retention marks a cleared value everywhere: on a record, in
its history ([A field with its own retention](16-built-in-services.md#a-field-with-its-own-retention))
and in an event. `<erased>` is erasure's, in a history's text; an event
is read back with its type, where only `none` fits.

Only Jadpo's own rows hold the event. A delivery's record keeps its state
and its last failure's code and kind, and a step's record keeps keyed
fingerprints of what it sent, never the value. What already left, a mail
sent or an event published outward, is the receiver's copy
([What erasure reaches](#what-erasure-reaches)), and what a subscriber
stored from the event is its own record, with its own retention. The dev
inbox and the timelines `jadpo dev` keeps are the developer's copies, on
their machine. A package's event takes no `retention:`: how long an app
keeps what it received is the app's to say.

### On an entity

The record is deleted, with whatever cascades from it. Use it for
invoices, as in [Erasure](#keeping-a-record-without-the-person-erasureretained),
or for accounts inactive for two years. Here an invoice goes six years
after it was issued, and its lines go with it:

```jadpo check project=retention-entity
config {
    invoice_retention: Duration {
        default: 2192d
    }
}

type InvoiceLineText = Text {
    max_length: 200
}

entity Invoice {
    id: Uuid
    number: InvoiceNumber
    issued_at: Instant {
        generated: Generated.on_create
    }

    retention: {
        after: config.invoice_retention
        since: issued_at
    }
}

entity InvoiceLine {
    id: Uuid
    invoice_id: Invoice.id {
        on_delete: OnDelete.cascade
    }
    text: InvoiceLineText
}
```

A record is deleted whether a lifecycle hides it or not, and so is every
record that cascades from it, records with a lifecycle among them, since
retention, like purge, is an operation the compiler generates. References
that are `OnDelete.cleared` are set to `none`, as for any delete
([References and `on_delete`](05-data.md#references-and-on_delete)).

A record an `OnDelete.restricted` reference holds, directly or through
what deleting it cascades to, can't be deleted, so its retention is an
error ([`data.retention_held`](../errors/data.retention_held.md)): say
what deleting it does to the record that holds it.

An entity that someone signs in as, the `user:` or `service:` of
[`principal { }`](08-identity.md), goes with its sign-in state when its
retention ends, or another record's retention cascades to it: its
sessions and API tokens, service keys, passkeys and sign-in links are
deleted in the same statement, so nobody can sign in as them again.

A `File` field's retention clears the field, and a record's deletes the
record, cascades included; either way the file's bytes are deleted once
no record holds them
([Deleting and erasing](16-built-in-services.md#deleting-and-erasing)).

### On a time-series entity

A [time-series entity](05-data.md#time-series-entities-on-timescaledb)'s
records go a partition at a time. Its `since:` is the entity's `time:`
field, and the purge schedule drops each partition whose whole span is
longer ago than `after:`, with TimescaleDB's `drop_chunks`, in place of
deleting its rows one by one. Here a sensor's readings are kept for 90
days:

```jadpo check project=kept-readings file=app.jadpo hidden
application {}
```

```jadpo check project=kept-readings file=config.jadpo hidden
config {
    reading_retention: Duration {
        default: 90d
    }
}
```

```jadpo check project=kept-readings file=domains/sensing/types/sensor_name.jadpo hidden
/// What a sensor is called.
type SensorName = Text {
    max_length: 80
}
```

```jadpo check project=kept-readings file=domains/sensing/entities/sensor.jadpo hidden
use sensing/types { SensorName }

/// A thermometer that reports readings.
entity Sensor {
    id: Uuid
    name: SensorName
}
```

`domains/sensing/entities/measurement.jadpo`:

```jadpo check project=kept-readings file=domains/sensing/entities/measurement.jadpo migrate=initial
use sensing/entities { Sensor }

/// One temperature a sensor reported.
entity Measurement {
    id: Uuid
    sensor_id: Sensor.id {
        on_delete: OnDelete.cascade
    }
    sampled_at: Instant
    temperature: Temperature

    time_series: {
        time: sampled_at
        partition: 1d
    }
    retention: {
        after: config.reading_retention
        since: sampled_at
    }
}
```

- **A record goes with its partition.** A partition is dropped once its
  newest possible time is past, so a record is kept for up to one
  `partition:` longer than `after:`: a day longer here. Choose a
  partition well inside the period when the period is a promise.
- **`since:` is the time field.** Another field would need the rows
  deleted one by one, which is what this saves, so it is
  [`data.retention_since`](../errors/data.retention_since.md). An entity
  kept by a `CalendarDate` has no `Instant` to count from, so it keeps no
  retention of its own.
- **Nothing cascades.** No other entity refers to a time-series entity,
  so dropping a partition deletes nothing else. A record cache's copies
  and the query caches over the entity are cleared, as for any purge.
- **The run's record** counts the partitions dropped (`partitions`) and
  the records they held (`items`), counted in the same transaction just
  before they are dropped. A run drops every partition that is due in one
  statement, which counts as one of its batches.

A field's `retention:` on a time-series entity clears its value row by
row, as on any entity, and erasure deletes a person's records row by row.

### Where the periods come from

The periods are settings in `config.jadpo`
([Settings](10-configuration-and-time.md#settings-configjadpo)), so they
are set per environment and appear in the report. `after:` names a
`Duration` setting that isn't secret, never a duration written in place
([`data.retention_period`](../errors/data.retention_period.md)). A run uses
the value the app started with, and a period that isn't above zero
deletes and clears nothing: the run fails instead.

`since:` names one of the record's `Instant` fields, bare, as a lifecycle
names them ([`data.retention_since`](../errors/data.retention_since.md)).
A record whose `since:` field is `none` isn't counted yet, so it is kept
until the field has a value and that time is past.

### When it runs

The compiler's built-in [purge schedule](12-jobs-and-events.md#the-purge-schedule)
applies retention, every hour, so an entity with a `retention:`, its own
or a field's, has a schedule such as `Invoice.purge` even without a
lifecycle, and an event or an email with a field's `retention:` has one
named after it, such as `VisitorArrived.purge`. A value or record goes at the first run once its `since:` is
longer ago than `after:`. Each run applies the entity's retention first,
then its lifecycle's `purge:`, then each field's retention, in small
batches, each logged, oldest first; the next hour's run carries on with
what one leaves. Its run record counts the records it deleted and the
values it cleared, and it emits no events.

Retention changes the database only. An event's field is the event's
own, so an event emitted holding a value copied from a record keeps it
when the record's retention ends: give the event's field a `retention:`
of its own ([On an event's or an email's field](#on-an-events-or-an-emails-field)),
or it is kept until the runtime removes the event, once every subscriber
has had it and a day has passed since it was emitted
([Events](12-jobs-and-events.md#declaring-an-event)). A backup keeps what
it held until it expires on the hosting platform's schedule.

No test runs retention, as none runs purge: the purge schedule has no
name a test can write, and moving a test's clock on runs no schedule
([Schedule tests](13-testing.md#schedule-tests)). It is the compiler's
own operation, proven by the compiler's live tests on both executors.

A person entity, or an entity holding marked fields, with no retention
and no purge is listed in the report as "kept until erased".

## What the compiler checks
<!-- topic: personal-data-checks (was what-the-compiler-checks) -->

- **Marked fields nothing reads.** A personal field that no query, output
  or action reads is an error
  ([`data.personal_unread`](../errors/data.personal_unread.md)), because you
  are holding data you don't use (data minimisation, Article 5). You can
  [decline](01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)
  it, with a reason, because a field kept for a legal reason may be read
  only by export. A test or a fixture reading a field doesn't count, and
  nor does an export, which reads every field. A field counts as read when
  a query reads it, code reads it off a record, a whole record is given
  back or put in an object, an event or a failure, it is sent through a
  connection, or `search:`, `unique:`, a provider's erasure key or the
  field that identifies a caller needs it. Only `personal:` marks a field
  here.
- **Erasure is complete.** Every reference into a person's records has an
  erasure outcome: a `restricted` one into records erasure deletes says
  what it does
  ([`data.erase_required`](../errors/data.erase_required.md)).
  `Erasure.anonymised` and `Erasure.retained`, on a reference or on the
  person's own field, have the nullable fields
  ([`data.erase_field_required`](../errors/data.erase_field_required.md))
  and retention
  ([`data.erase_retention_required`](../errors/data.erase_retention_required.md))
  they need. An `erase:` erasure never reads is refused
  ([`data.erase_unreached`](../errors/data.erase_unreached.md)), and so
  is one on the person's own field that says anything but
  `Erasure.retained`, or on an unmarked one
  ([`data.erase_own_field`](../errors/data.erase_own_field.md)). A person
  another store refers to goes only by erasure
  ([`data.person_removal_across_stores`](../errors/data.person_removal_across_stores.md)).
- **Erasure lasts.** An app that erases someone names where the log is kept
  ([`data.erasure_log_required`](../errors/data.erasure_log_required.md)),
  somewhere restoring a person's database can't take it back
  ([`data.erasure_log_store`](../errors/data.erasure_log_store.md)).
- **What is kept is read only for the reason it is kept.** A query saying
  `include_erased: true` reads only `id` and the retained fields
  ([`query.include_erased_reads`](../errors/query.include_erased_reads.md)),
  on an entity that keeps someone's record
  ([`query.include_erased_unused`](../errors/query.include_erased_unused.md)).
- **No personal data erasure can't reach.** A marked field on an entity
  erasing a person never reaches is
  [`data.personal_unreachable`](../errors/data.personal_unreachable.md).
  Erasure reaches a person, the records that refer to them, and the
  records that refer to what it deletes, never past a record it keeps. So
  a marked field that erasure can't find needs you to refer to the person,
  or to mark the entity `person: true`. A field is marked here only by
  its `personal:`: a
  standard type that is personal data whatever holds it, such as a
  `PhoneNumber`, an `Email` or a `PersonName`, is hashed in logs and its reads
  recorded, but a shop's own phone number, address or manager's name doesn't
  make the shop a person. With
  the completeness check above, every stored copy of what is marked can be
  reached.
- **What leaves can be erased.** A connection that receives personal data
  and can't erase it needs a person's acceptance
  ([Erasure at providers](#erasure-at-providers),
  [`acceptance.missing`](../errors/acceptance.missing.md)). A project's first
  commit has nothing to compare with, so there it is a notice for a person,
  and the next change is refused until one accepts it
  ([What a first record holds](18-records-and-manifest.md#what-a-first-record-holds)).
- **What a package sends is labelled.** Every field an operation of a
  package the app can change sends carries a category, a standard type
  that is personal data or `personal: none`
  ([`package.personal_unlabelled`](../errors/package.personal_unlabelled.md)),
  and no personal data is given to a `none` field
  ([`data.personal_into_unmarked`](../errors/data.personal_into_unmarked.md))
  ([What a package sends](#what-a-package-sends)).
- **Sensitive fields stay out of caches.** A cache on an entity that holds
  one leaves those fields out.
- **A public cache keeps no personal data.** A route saying `cache: immutable`
  can't give a marked field, sensitive or not, or a standard type that is
  personal data, such as `PhoneNumber` or `Email`, marked or not, directly or through what it
  calls ([`route.cache_invalid`](../errors/route.cache_invalid.md)), since no
  erasure reaches a copy a CDN holds. It counts what
  [the report](#where-personal-data-goes) counts.
- **A person decides what anyone may read.** Personal data on an entity whose
  `read:` lists `Access.public` has nothing to compare with in a project's first
  record, so it is a notice for a person, and `check` still passes
  ([What a first record holds](18-records-and-manifest.md#what-a-first-record-holds)).
- **Retention can be carried out.** A field's retention clears a field
  that can be `none` and that no lifecycle owns or reads, an entity's
  deletes records nothing `restricted` holds, and every period is a
  `Duration` setting ([Retention](#retention)).

There is no `purpose:` setting and no consent model in the language.
Purposes and lawful bases belong in your privacy notice, which you write
from the report. Consent is ordinary application data, such as a `Consent`
entity holding the purpose and when it was given and withdrawn.

## Data requests
<!-- topic: data-requests -->

`privacy:` in `app.jadpo` turns on generated routes for a person's
requests to export or erase their data, once it says more than
`erasure_log:`. Jadpo generates the endpoints only, never the pages: your
frontend builds the page, and a recipe can show you one. There are three
ways a request starts.

### Self-service by email

`privacy: { self_service: {} }` turns it on. Anyone can ask by email
address, without signing in:

1. Your frontend posts the address to `POST /privacy/requests`
   (`address`, and `locale` if your frontend has chosen a language). It
   answers `202` for every address, so it never reveals who has an
   account, and sends an email to check the address.
2. The email's single-use link opens your frontend's path, set as
   `self_service: { link: "/privacy/confirm" }`, at the browser origin,
   with a token.
3. That page posts `POST /privacy/requests/confirm` (`token`, and `kind`:
   `export` or `erasure`) to create the request. It answers `202` with
   `request_id`, `kind` and `deadline`.
4. The erasure confirmation email has a cancel link, which opens
   `self_service: { cancel_link: "/privacy/cancel" }`. That page posts
   `POST /privacy/requests/cancel` (`token`), which answers `204`.

Loading a frontend page uses up nothing, so a mail scanner that follows
the links confirms and cancels nothing.

### Signed in

`POST /privacy/export` and `POST /privacy/erasure` need a recent sign-in
([`RouteAuthentication.fresh`](08-identity.md#check-the-caller-again-routeauthenticationfresh))
and act only on the caller's own record: there is no person id to pass.
Each answers `202` with `request_id`, `kind` and `deadline`. Export delivers
a download link when it is ready. A person who asks for a second erasure
while one is waiting gets the same request back, so one cancel link cancels
the one there is.

### Made by staff

Requests received by email or phone are made through generated actions,
after staff have checked who the person is. You grant them in
`policy.jadpo`, as `privacy.create_request: [StaffRole.support]`, a role
held across the whole application, since anyone it lets in may start an
erasure of anyone's data. An action of yours calls
`privacy.create_request(user_id, kind, identity_check)`, which gives a
`PrivacyRequestAccepted`. Each request records who created it and how the
person's identity was checked. The export still goes to the person's own email, never to the
staff member.

A schedule or subscriber never makes a request. The only erasure that
happens on a schedule is retention's.

### Exports

An export is delivered as a single-use download link that expires after 7
days, never as an attachment. The file is encrypted at rest and deleted
when the link expires, and every download is in the access records. You
set where the files are kept in `privacy: { exports: { store: keep: } }`.
`store:` names a store of files, and every application that takes requests
names one. `keep:` says how long a link and its file last, 7 days unless it
says, from `1d` to `30d`.

The link opens your frontend's page, set as `exports: { link: }`,
`/privacy/download` unless it says, with a token. That page posts
`POST /privacy/exports/download` (`token`), which answers the file and
uses the link up, so a mail scanner that follows the link spends nothing.
The file is encrypted under a key made from the token, which is kept only
as a digest, so neither the store nor the database can open it. A file a
person's records hold is exported as a link that lasts as long as this one
does. A used link, one that has ended and one that was never a link all
answer `privacy_link_expired`. The file goes as the link is used, and in any
case as it ends.

An application that writes its own routes calls `privacy.download(token)`,
which gives a `PersonalDataExport`, used up the same way.

### Erasures

An erasure waits out a cooling-off period your app sets, 14 days by
default, in `privacy: { erasures: { cooling_off: } }`, from `1d` to `21d`,
and the confirmation email has a cancel link. When the period ends the
person is erased as [`erase`](#erasing-someone) erases them, each provider
is asked, and the request waits for every one of them. The completion
email says what was kept and why, since the person must be told, and goes
once every provider has confirmed. So an entity marked `Erasure.retained`
needs a wording in its domain's language files, which the email lists, by
the entity's name in `lower_snake_case`:

```jadpo fragment
// domains/accounts/translations/en_gb.jadpo
translations {
    invoice: "Invoices, which tax law makes us keep"
}
```

Missing it is `translation.wording_missing`. An application that takes
requests names an [erasure log](#what-erasure-doesnt-rewrite) too, since
the runtime erases someone for it
([`data.erasure_log_required`](../errors/data.erasure_log_required.md)).
Once a person is erased their address can't be read, so it goes into the
outbox until the completion email has gone out, as a provider's key does,
and nothing else holds it.

### Deadlines and events

Every request is a record with its one-month legal deadline.
[`jadpo privacy requests`](14-tooling.md#jadpo-privacy) lists them, and the
console, not built yet, will. One still open a week before its deadline
raises an alert, a log event `privacy.alert` with `alert:
request_nearing_deadline`, once. One still open when its deadline passes
raises `request_overdue` the same way and emits `PrivacyRequestOverdue`.

Each step emits an event: `PrivacyRequestReceived`, `PrivacyExportReady`
(with the download link), `PrivacyErasureScheduled`,
`PrivacyErasureCompleted` and `PrivacyRequestOverdue`. The built-in
emails are subscribers to these events. Your app can add its own, to
post to Slack or a CRM, say, or replace the emails. With no mail
connection, the compiler requires a subscriber that delivers
`PrivacyExportReady`
([`email.connection_required`](../errors/email.connection_required.md)).

| Event | Its fields besides `request_id` and `user_id` |
|---|---|
| `PrivacyRequestReceived` | `kind`, `source`, `deadline` |
| `PrivacyExportReady` | `download_link: Url`, `expires_at: Instant` |
| `PrivacyErasureScheduled` | `erases_at: Instant`, `cancel_link: Url` |
| `PrivacyErasureCompleted` | `completed_at: Instant` |
| `PrivacyRequestOverdue` | `kind`, `deadline` |

Each piece of this work is kept as a delivery, due when it is: an export at
once, an erasure when its cooling-off ends, the deadline's alert and event
at their times. So each is retried and shown as any delivery is
([Retries and giving up](12-jobs-and-events.md#retries-and-giving-up)), and
`clock.advance` reaches them in a test.

### Protection

The routes have [rate limits](16-built-in-services.md#rate-limits), their
links are single-use and short-lived, and every step is in the access
records.

### Changing the routes

These routes take `path:` and `generate_routes: false` like every
[generated route](07-http.md#generated-routes). They run over generated
`privacy.request(address, locale)`, `privacy.confirm(token, kind)` and
`privacy.cancel(token)` operations, which keep every protection and which
an action of yours calls once `generate_routes: false` switches the routes
off.

### The privacy emails

The privacy emails are the address check, export ready, erasure confirmed
and erasure completed. They are [built-in emails](16-built-in-services.md#built-in-emails),
which you can change as much as you need, in five levels:

1. Jadpo's own email, as it comes.
2. Its words, changed in the root `translations/` folder under
   `jadpo: { }` ([Translations](10-configuration-and-time.md#jadpos-and-packages-text)).
3. Your app's shared email layout.
4. Your app's own `EmailMessage`, with `email:`.
5. Your app's own sending, with `send:`.

They go through your app's one `email:` connection in `application { }`,
and need `application { display_name: }`.

Each email has a built-in type, and a request type for `send:`:
`PrivacyAddressCheckEmail`, `PrivacyExportEmail`,
`PrivacyErasureConfirmedEmail` and `PrivacyErasureCompletedEmail`. You set
them in `privacy: { emails: { address_check: { } export_ready: { }
erasure_confirmed: { } erasure_completed: { } } }`. Each entry takes
`email:` or `send:`, never both. Their fields are on the
[Built-in services](16-built-in-services.md#built-in-emails) page.

## Access records
<!-- topic: access-records -->

Every export and erasure is recorded: who asked, for which person's `id`,
and when, never the values. So is every read of a sensitive field. These
are log events kept for a long time, so your organisation can show a
regulator what it did.

Reads of ordinary personal data aren't recorded one by one.

An export is `privacy.exported`, written when it starts, and an erasure
`privacy.erased`, for each person it erased, once it has committed, so an
erasure that rolls back leaves none. A data request's steps are
`privacy.request_asked` (an address asked), `privacy.request_received` (a
request was made) and `privacy.request_cancelled`, each holding the request's
`privacy_request_id`, `person_id`, `kind` and `source` where it has them. A read of a sensitive field is
`privacy.read`, one event for each record it reads, naming the sensitive
fields it reads. A search of a sensitive field counts as reading it, for
each record it finds, whether or not the record's output holds it.

Each holds `at`, `by` (`user`, `service`, `application` or `no_caller`),
`user_id`, `service_id`, `request_id`, `entity`, and `kept: "long"`, which
is what an operator's retention keeps it by. A read holds the record's
`record_id` and the `person_id` of the record's person: the record's own
`id` on a person's record, or the first reference to a person the entity
declares. A record with no reference to a person says `person_id: null`.

## Where data is stored
<!-- topic: where-data-is-stored -->

Each store is one database in one place. Data that must stay in the EU
lives in a deployment whose stores are in the EU. An app serving several
regions runs one deployment per region ([Stores](05-data.md#stores)).

There is no region setting in source. Instead, the report lists each
store with the configuration setting that says where it is.

## The personal-data report
<!-- topic: the-personal-data-report -->

`jadpo check` writes `build/report/personal-data.md` and a `.json` twin,
in the same form as its other reports ([The suggestions report](14-tooling.md#the-suggestions-report)).
For each person entity it lists:

- every marked field, with its category, entity, store and caches;
- the queries that say `include_erased: true`;
- who may read it, from policy;
- its retention, or "kept until erased";
- what erasure does to each record that belongs to the person;
- every connection a marked field is sent to, and whether its copy is
  erased by the provider's `erasure:` or kept for an accepted reason;
- keys copied into the outbox for erasure at providers, while they wait;
- the step records of actions with
  [several changing calls](12-jobs-and-events.md#several-changing-calls-in-one-action),
  which hold providers' answers, encrypted, until the action commits (an
  answer over 1 MB is a fault);
- the prompts whose calls and answers are kept, with their store and how
  long ([Keeping prompts and answers](21-ai.md#keeping-prompts-and-answers));
- connections holding OAuth grants, and whose grants they are;
- sensitive fields, flagged.

That is most of a record of processing activities (Article 30). Your team
adds what the compiler can't know: the purpose of each use, the lawful
basis, and the organisation's details.

Changes to the report appear in the approval review, the summary of a
change a person signs off before it ships
([Review and sign-off](14-tooling.md#review-and-sign-off)). So a pull
request that starts sending email addresses to a new provider is seen by
a person before it ships.

### Where personal data goes

The report lists each connection personal data leaves through, the hosts
that connection reaches and, for each one, every marked field and every
standard type that is personal data sent through it, by what sends it.
`jadpo check` writes the report only for a project with no errors. Where a body doesn't
check, nothing can say what it sends, so a check that fails takes the last
report away rather than leave one that says less than the code does.

A connection is listed for each of the ways a value leaves the app:

| Through | What counts |
|---|---|
| A provider's operation | What it is given, and what its input's type holds, a package's marks among them |
| A package's action | Everything it is given, whatever the action then does, and what its own operations send |
| A store of files | What goes in a file `put` there, and each row a writer puts in one |
| A model | Each prompt built and each text sent for an embedding, through the connection `ai:` names |
| An email | Each one emitted, and a magic link's address, through the connection `email:` names |
| A webhook's reply | What the reply or a failure's client field holds, through the connection the webhook came from |

The report never says data stays when it may leave. When the compiler can't
tell, it counts as reaching:

- The compiler follows a value as it does for
  [what reaches a model](21-ai.md#following-personal-data): through
  variables, your app's functions and actions, standard operations, lists,
  objects, a batch's items and a query's `Output`. A parameter is followed
  to what every caller passes, and an event's part to what every `emit`
  put there.
- What decided a value leaves with it. A value made under an `if` or a
  `match` on a marked field, or a call made under one, sends that field, and
  the report says it only decided what was sent.
- A value counts for what its type says, however it got there: a value of a
  marked field's type, `caller.subject` among them, and a whole parameter by
  everything its type holds. So an action only a route calls counts for its
  input's type.
- A library's function gives back anything it was given, in any part, since
  nothing follows that code.
- A provider's answer may hold anything its call was sent, in any part. So
  an id a provider made counts as the name it was made from when it is sent
  on to another connection, and its row says "may be in a provider's answer"
  rather than "sent". This is for the report and
  [the acceptance](#erasure-at-providers) alone: storing that id or sending it
  to a model doesn't need the name's marks.

Stores aren't in this list: what each keeps is in the report's sections on
each person entity and on stores. A marked field's caches are those a
query whose records give it keeps its results in, beside its store, and
in its `caches` in the `.json` twin.

Each connection says what becomes of its copy when a person is erased: the
provider's call and the field holding its key, the app's own store, or kept,
with why and an acceptance's reason. A key that is itself personal data is
listed in a section of its own, since it waits in the outbox until its
provider confirms ([Erasure at providers](#erasure-at-providers)).

`jadpo package check` shows the same for a package, whoever calls it: what
each of its operations sends, from its input's type and what its actions and
subscribers read off marked fields, and the hosts it goes to
([What a release shows](11-integrations.md#what-a-release-shows)).

## Encrypted fields
<!-- topic: encrypted-fields -->

An entity field can be stored encrypted. It is sealed with your app's one
`field_encryption_key:` when it is written and opened when it is loaded,
so your code reads it as it reads any field, and a copy of the database
holds only sealed bytes. A clinic keeps each consultation's notes that way:

```jadpo check project=encrypted-notes file=app.jadpo
application {
    connections: {
        main: {
            driver: Driver.postgres
            url: config.database_url
        }
    }
    field_encryption_key: config.field_encryption_key
}
```

```jadpo check project=encrypted-notes file=config.jadpo
config {
    database_url: PostgresUrl
    field_encryption_key: EncryptionKey
}
```

```jadpo check project=encrypted-notes file=domains/clinic/types/clinical_note.jadpo hidden
/// What a clinician wrote.
type ClinicalNote = Text {
    max_length: 2000
}
```

```jadpo check project=encrypted-notes file=domains/clinic/entities/consultation.jadpo
use clinic/types { ClinicalNote }

/// A consultation, whose notes only the application can read.
entity Consultation {
    id: Uuid
    notes: ClinicalNote {
        encrypted: true
    }

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=encrypted-notes file=domains/clinic/actions/record_consultation.jadpo hidden
use clinic/entities { Consultation }

/// Records a consultation.
action record_consultation(notes: Consultation.notes) -> Consultation {
    return Consultation.create {
        set: {
            notes: notes
        }
    }
}
```

```jadpo check project=encrypted-notes file=domains/clinic/actions/record_consultation.test.jadpo migrate=initial
use clinic/entities { Consultation }

test "a consultation's notes read back as they were written" {
    var written_up: Consultation = record_consultation("Allergic to penicillin.")
    assert written_up.notes == "Allergic to penicillin."
    var read_back: Consultation = attempt Consultation.get(written_up.id)
    assert read_back.notes == "Allergic to penicillin."
}
```

A field of any stored type may be `encrypted: true`, whatever columns it
would have had: it is kept as its type's JSON, sealed, in one `bytea`, so
it holds as much as a structured field does. Each value is bound to its
column and its record's `id`, so moved to another row it opens for no one,
and one value sealed twice gives different bytes.

A key type, a `TotpSecret` and a `SecretText` are always kept sealed, in a
field of their own, whether or not the field says so, and `encrypted:
false` on one is refused
([How a secret is kept](19-standard-library.md#how-a-secret-is-kept)).
There are no per-person keys (see [Erasure](#what-erasure-doesnt-rewrite)).
Keys can also be held as data: a key per device or person in a key-type
field, usable only as a `crypto` call's `key:`
([A key is never a value](19-standard-library.md#a-key-is-never-a-value)).

Every field sent to an AI model is listed in the report above
([Following personal data](21-ai.md#following-personal-data)).

### What a sealed field can't do

Only your app can read a sealed column, and its bytes change every time it
is written, so nothing that has the database read it can work.
`data.encrypted_field_used` refuses a sealed field in:

- a unique rule or an index;
- a query's filter, ordering or group;
- a search's `fields:`;
- a lifecycle's conditions and the fields it sets, and a retention's or a
  purge's `since:`;
- a value the database works out in an update by `id`;
- a computed backfill, which is SQL or runs without the key;
- a failure's fields, since a failure is written to the log.

What the database itself has to read can't be sealed at all:
`data.encrypted_field_invalid` refuses `encrypted:` on the `id`, a
reference, a generated field and a `File`.

Reading one in an action and answering with it is fine, and policy decides
who may. A field's `retention:`, and erasure, clear a sealed value as they
clear any. The history of an [audited](16-built-in-services.md#audit-trail)
record says a sealed field changed and never what it held. Spans and
runtime logs carry no field's value at all.

### The key

`field_encryption_key:` is written at the top of `application { }`, and
reads an `EncryptionKey` setting: 32 random bytes, written as 43 Base64url
characters. A `SigningKey` won't do (`data.field_encryption_key_invalid`).
Your app needs one only when it has an encrypted, key-type, `TotpSecret` or
`SecretText` field, and then `data.field_encryption_key_required` says so at
the first of them. The key your fields are sealed with is derived from the
setting for this one use, so a `crypto.encrypt` call of your own under the
same setting never meets them.

| Where | How it is given |
|---|---|
| Your machine | `jadpo config set field_encryption_key --generate` writes 32 random bytes into `.env.local` and prints nothing. `jadpo config check` then says `set`, and `jadpo dev` refuses to start until it is |
| A native server | `FIELD_ENCRYPTION_KEY` in the environment or from a secret manager. `jadpo config generate field_encryption_key` makes one, only into a pipe; at a terminal it refuses |
| Workers | A Wrangler secret, which `jadpo build` lists in `secrets.required`. `jadpo config push --workers <program>` makes one and stores it, shown to no one ([Values on Workers](10-configuration-and-time.md#values-on-workers-jadpo-config-push)) |
| Tests | `jadpo test` makes a throwaway key for each run, as it does every secret |

### Rotating the key

To replace the key without taking the app down:

1. Set the new key as `FIELD_ENCRYPTION_KEY`, and move the old one to
   `FIELD_ENCRYPTION_KEY_PREVIOUS`. New values are sealed with the new key,
   and values sealed with either read.
2. An app that keeps anything sealed has a built-in schedule,
   `field_encryption.reseal`, that runs every hour. While `_PREVIOUS` is set
   it rewrites rows still under the old key, at most 20 batches of 500 a run,
   and changes nothing else about them. `jadpo schedules` lists it, and
   `jadpo schedules run field_encryption.reseal` starts a run.
3. `jadpo config rotation` counts each sealed field's rows against both keys.
   When it says `FIELD_ENCRYPTION_KEY_PREVIOUS can go`, remove it.

A key held in a key-type field rotates by being replaced: store a new one,
as `crypto.new_key(as: EncryptionKey)` makes it.

### What can't be undone

Sealing trades one risk for another, and some of what follows has no fix:

- **Losing the key loses every sealed value for good.** Backups don't help,
  because they hold the same sealed bytes. Keep an offline copy of the key,
  somewhere apart from your backups.
- **Removing `_PREVIOUS` too soon, or rotating twice before the re-seal has
  finished, loses the rows still under the older key.** Removal is safe only
  once `jadpo config rotation` says so. Each rotation starts with a run of
  it.
- **A restored backup needs the key it was written with.** Keep each old key
  for as long as you keep a backup written under it, in your secret store
  rather than beside the backups
  ([What a restore needs](#what-a-restore-needs)).
- **A key leaked together with a copy of the database can't be fixed by
  rotating.** Rotating protects what is written from then on, and the copy
  still opens with the old key. Treat that as a breach of everything sealed.
- **Turning `encrypted:` on or off needs a data migration.** `jadpo migrate
  new` refuses it, since stored values would have to be sealed or opened one
  by one with a key SQL never sees. Add a new field with the setting you
  want, copy each record's value across in an action, then retire the old
  field. Its column keeps what it held, in the clear when you are turning
  encryption on, until you [drop it](05-data.md#removing-data). The same goes
  for a new required sealed field, and a narrower type on one.

## What this does not cover
<!-- topic: what-this-does-not-cover -->

The report says plainly what Jadpo covers and what it doesn't:

- **Covered by the language:** minimisation and storage limitation,
  access, rectification (by ordinary updates), erasure, portability,
  privacy by design, records of processing (most of Article 30), and
  security of processing.
- **Supported, but your app's choice:** restriction and objection, and
  consent.
- **Not code at all:** the lawful basis, the privacy notice, data
  protection impact assessments (DPIAs), processor contracts, and the data
  protection officer (DPO).
- **Still to add:** breach notification, which lists the people whose
  marked data a breached store or provider held, from the report and
  access records; and international transfers, where provider packages
  declare where data is processed and the report shows it.

This is not legal advice. A privacy professional reviews the report.

## What is built
<!-- topic: personal-data-built -->

| Feature | Status |
|---|---|
| `personal: PersonalData.<category>` on an entity's, an event's or an email's field, or an object's, input's or output's a package declares | Built: it is read and checked against the fourteen categories for the [AI](21-ai.md) page's check of what reaches a model and for [where personal data goes](#where-personal-data-goes), and a marked field on an entity erasure never reaches is `data.personal_unreachable`. On an app's own object, input or output it is `type.unknown_setting`. A marked field no query, output or action reads is `data.personal_unread`. |
| `person: true` | Built: an entity marked `person: true` is a person, and every record that refers to one directly belongs to them. The build's manifest shows each person under its entity as a `person` node, listing the references its records belong through (`through`) and the fields erasure keeps of their record (`retained`). |
| `retention:` on a field or an entity | Built: the entity's hourly purge schedule clears a nullable field's value, or deletes the record with what cascades from it and the sign-in state of everyone it deletes who signs in, cascades included, at the first run once `since:` is longer ago than `after:`, a `Duration` setting; a `File`'s bytes go once no record holds it ([Files](16-built-in-services.md#deleting-and-erasing)); each problem under [Retention](#retention) is an error where it is written. On an event's or an email's field, its own hourly purge schedule replaces the value with `none` in the outbox of every store and in the queue messages parked as the event, the rows staying, interpreted and compiled ([On an event's or an email's field](#on-an-events-or-an-emails-field)). The graph holds a `retention` node for each, under its field or entity, with its period and `since:`. |
| Retention on a time-series entity | Built: the purge schedule dropping each partition wholly past `after:` with `drop_chunks`, `since:` held to the `time:` field, the caches cleared and the run's counts of partitions and records ([On a time-series entity](#on-a-time-series-entity)). |
| `erase:` on a reference or the person's own field | Built: each problem under [Erasure](#erasure) and "Erasure is complete" is an error where it is written, and a reference to a person from another store, which says `erase:` and no `on_delete:` ([Records in another store](#records-in-another-store)). |
| `include_erased:` on a query | Built: it finds the people erasure keeps a record of too, and is held to what they keep. |
| `User.erase(id)` | Built: for a caller with `delete` on the person's record, one statement deletes the record, hidden or not, with the sign-in state of anyone it deletes who signs in, and deletes, anonymises or keeps each record of theirs as its reference says, however deep, records with a lifecycle removed outright. A record that belongs to several people keeps its marked fields until the last of them is erased, and another person's own record loses only the reference ([Records that belong to several people](#records-that-belong-to-several-people)). The person's own record stays field by field, hidden, where one of their fields says so ([The person's own record](#the-persons-own-record)). The bytes of each `File` it deletes or clears go once it commits ([Files](16-built-in-services.md#deleting-and-erasing)), and an audited record it deletes takes its history with it. Records in another store go by a generated subscriber once it commits, retried and shown ([Records in another store](#records-in-another-store)); it emits [`PersonErased`](#who-was-erased-personerased) in its transaction; and each person erased has an entry in the log, replayed at every start, on `jadpo dev`, a native deployable and a Worker ([What erasure doesn't rewrite](#what-erasure-doesnt-rewrite)). Every entry every cache holds is deleted once it commits, and again as each other store's share does. An audited record it keeps keeps its history, with `<erased>` in place of the person's values ([Erasure and the records it keeps](16-built-in-services.md#erasure-and-the-records-it-keeps)). Each provider a connection's `erasure:` names is asked to erase the person after the commit, by a generated subscriber ([Erasure at providers](#erasure-at-providers)). |
| `User.export(id)` | Built: `PersonalDataExport`, its JSON document and its count of records, for a caller with read on the person's record: the person, every record erasure deletes with them and every record kept that refers to one, hidden or not, in every store, each with the API's field names and no credential, with each entity's retention and the connections it leaves through, interpreted and compiled. After a test's erasure commits and delivers, the runtime checks the person's export holds nothing, a fault if it doesn't, and `jadpo test` writes such a test for each person entity no test erases ([Tests generated for each route](13-testing.md#tests-generated-for-each-route)). A `File` is exported as its signed link, however deep a structured value holds it ([Downloading](16-built-in-services.md#downloading)). |
| `privacy:` in `application { }` and its routes | Built, interpreted and compiled: `erasure_log: { store: }`; `self_service:`, `path:` and `generate_routes:`; `exports:`, `erasures:` and `emails:`; `POST /privacy/requests`, `/requests/confirm`, `/requests/cancel` and `/exports/download`; signed-in `POST /privacy/export` and `/privacy/erasure`; `privacy.create_request`, `.request`, `.confirm`, `.cancel` and `.download`; each request a record with its deadline and its events; an export kept encrypted and given once; an erasure after its cooling-off, its cancel link and a completion email saying what was kept once every provider has confirmed; the alert and `PrivacyRequestOverdue` at the deadline; every email at its five levels; and `jadpo privacy requests`. A `File` a person's records hold is exported as a link that lasts as long as the export's. Exports and the erasure log may be kept in a store of files on either driver: the disk driver, native only, or the S3 driver, natively and on Workers. `erasure_log: { reader: }` and `GET /privacy/erasure-log`, the log a page at a time for a backup service's own key, interpreted, compiled and on Workers ([What a backup service reads](#what-a-backup-service-reads)). |
| Encrypted fields | Built: `encrypted: true`, key-type, `TotpSecret` and `SecretText` fields, sealed on write and opened on read, interpreted, compiled and on Workers; each refusal above; rotation through `_PREVIOUS`, with `field_encryption.reseal` and `jadpo config rotation`; a start that wasn't given the key a sealed value was sealed with doesn't serve, on `jadpo dev`, a native deployable and a Worker ([What a restore needs](#what-a-restore-needs)). |
| The personal-data report | Built: `jadpo check` writes `build/report/personal-data.md` and `.json`, for a project with no errors: for each person entity, every marked field with its category, store, who may read it and its retention or "kept until erased", what erasure does to each record, and the queries that say `include_erased: true`; each store with the setting that says where it is; [where personal data goes](#where-personal-data-goes), with whether each connection's copy is erased or kept for an accepted reason; keys waiting in the outbox; step records; and what the language covers. `jadpo package check` shows what a package sends, and the approval review shows the report's difference from the before side's, a person, a store and a connection at a time. Each marked field's caches, beside its store. The connections holding OAuth grants, whose grants they are, their scopes and what erasing the owner does to them, and their difference in review a connection at a time. |
| `erasure:` on a package and on a connection | Built: each is read and checked, a connection that receives personal data and can't erase it needs an `ErasureNotPossible` acceptance, and after an erasure commits a generated subscriber calls each connection's erasure operation, retried until its provider confirms ([Erasure at providers](#erasure-at-providers)). |
| Marked fields in logs | Built: a marked field and a standard type that is personal data, written as a keyed hash in a failure's log event and an audited entity's history, interpreted and compiled. |
| Sensitive fields and access records | Built: `privacy.exported`, `privacy.erased` once it commits, and a `privacy.read` event for each record a read of a sensitive field reads, a search among them, interpreted and compiled. A `create` or `update` that returns the record makes none, since the code wrote what it holds; an aggregate reads no one record, so it makes none. |
| `<Entity>.lookup(email: address)` | Built, interpreted and compiled: one record by an exact match on a unique `Email` field of an entity every tenant shares, behind the calling action's line, checked as it starts, with its `id` always given and its other fields proved against the entity's `read:`. |
| A label on every field a package sends (`personal: none`) | Built: a category, a standard personal type or `personal: none` on each field an operation sends, however deep, an unlabelled one `package.personal_unlabelled` at the publishing bar and in an app's own integration; personal data given to a `none` field `data.personal_into_unmarked`, declinable, its declines listed in the report; and each `none` field in a release's facts, with a label moved to `none` in its change record ([What a package sends](#what-a-package-sends)). |

## Errors

Every error this page's checks produce, with an example that triggers
it and the compiler's real output from `jadpo check`.

- [`acceptance.missing`](../errors/acceptance.missing.md)
- [`connection.value_invalid`](../errors/connection.value_invalid.md)
- [`data.encrypted_field_invalid`](../errors/data.encrypted_field_invalid.md)
- [`data.encrypted_field_used`](../errors/data.encrypted_field_used.md)
- [`data.erase_field_required`](../errors/data.erase_field_required.md)
- [`data.erase_own_field`](../errors/data.erase_own_field.md)
- [`data.erase_required`](../errors/data.erase_required.md)
- [`data.erase_retention_required`](../errors/data.erase_retention_required.md)
- [`data.erase_unreached`](../errors/data.erase_unreached.md)
- [`data.erasure_log_reader_invalid`](../errors/data.erasure_log_reader_invalid.md)
- [`data.erasure_log_required`](../errors/data.erasure_log_required.md)
- [`data.erasure_log_store`](../errors/data.erasure_log_store.md)
- [`data.lookup_not_email`](../errors/data.lookup_not_email.md)
- [`data.lookup_not_unique`](../errors/data.lookup_not_unique.md)
- [`data.field_encryption_key_invalid`](../errors/data.field_encryption_key_invalid.md)
- [`data.field_encryption_key_required`](../errors/data.field_encryption_key_required.md)
- [`data.person_removal_across_stores`](../errors/data.person_removal_across_stores.md)
- [`data.personal_into_unmarked`](../errors/data.personal_into_unmarked.md)
- [`data.personal_unread`](../errors/data.personal_unread.md)
- [`data.personal_unreachable`](../errors/data.personal_unreachable.md)
- [`data.privacy_person_required`](../errors/data.privacy_person_required.md)
- [`data.privacy_setting_invalid`](../errors/data.privacy_setting_invalid.md)
- [`data.reference_across_stores`](../errors/data.reference_across_stores.md)
- [`data.retention_field_required`](../errors/data.retention_field_required.md)
- [`data.retention_held`](../errors/data.retention_held.md)
- [`data.retention_lifecycle_field`](../errors/data.retention_lifecycle_field.md)
- [`data.retention_period`](../errors/data.retention_period.md)
- [`data.retention_since`](../errors/data.retention_since.md)
- [`package.personal_unlabelled`](../errors/package.personal_unlabelled.md)
- [`package.provider_invalid`](../errors/package.provider_invalid.md)
- [`policy.lookup_unchecked`](../errors/policy.lookup_unchecked.md)
- [`query.include_erased_reads`](../errors/query.include_erased_reads.md)
- [`query.include_erased_unused`](../errors/query.include_erased_unused.md)
- [`type.lookup_context`](../errors/type.lookup_context.md)
