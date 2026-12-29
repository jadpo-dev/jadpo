# `acceptance.missing`

A change could break someone else or widen who can do what, and no acceptance this change adds says a person agreed to it.

## Why Jadpo refuses it

Some changes can hurt someone outside the code:

- removing a field a client reads
- opening a route to anyone, or adding a caller to a grant
- reaching a new outside host
- declining a security rule
- creating a domain
- installing a package from git
- a migration removing data ([Removing
  data](../language/05-data.md#removing-data))
- sending personal data to a connection that can't erase it

Whether such a change is safe depends on who relies on the old
behaviour, which the code can't know.

So a person decides. `jadpo check` compares the change with the default
branch where this branch left it, and fails on each such change until an
acceptance the change adds lists it. An acceptance is a small file in
`acceptances/` that lists the changes and says why, in a person's words.

## What it looks like

A book catalogue's `BookView` stops sending each book's `author`, and
`jadpo api update` rewrites the API record without it. Then:

```sh
jadpo check
```

```text
error: removing an output field can break clients: main.BookView.author
 --> api/main.jadpo_record:21:1
   |
21 | output BookView
   | ^^^^^^^^^^^^^^^ ApiChange.output_field_removed
  reason: Clients that read it find it gone. So a person accepts it: no acceptance this change adds lists `main.BookView.author: ApiChange.output_field_removed`.
  next: Stop and ask your user whether to accept this, saying what it allows and for whom: the decision is theirs, and a general go-ahead isn't one. Once they agree to this change, `jadpo acceptance new <purpose>` writes it, and its reason quotes their words (human)
  rule: acceptance.missing
  help: https://jadpo.dev/docs/errors/acceptance.missing

check failed: 1 error, 7 files
```

`(human)` at the end of the `next:` line tells your coding agent to stop
and ask you which fix you want, because the choice is yours to make: it
decides whether your API's clients lose the `author` field.

One kind isn't a change a branch makes. A connection that receives personal
data and can't erase it needs a person for as long as that is so, whichever
branch first finds it:

```text
error: a connection that can't erase the personal data it receives needs a person: couriers
 --> app.jadpo:9:9
  |
9 |         couriers: {
  |         ^^^^^^^^ ErasureNotPossible.data_stays
  reason: Erasing a person asks each provider that holds their data to erase it, and this one can't be asked. Here: connection `couriers` keeps `User.email` after a person is erased: `AcmeCouriers.v1` declares no `erasure:`. So a person says why the data stays: no acceptance lists `couriers: ErasureNotPossible.data_stays`.
  next: Declare the package's `erasure:` and name the connection's `erasure: { key: }`, or stop and ask your user whether to accept this, saying what it allows and for whom: the decision is theirs, and a general go-ahead isn't one. Once they agree to this change, `jadpo acceptance new <purpose>` writes it, and its reason quotes their words (human)
  rule: acceptance.missing
  help: https://jadpo.dev/docs/errors/acceptance.missing

check failed: 1 error, 7 files
```

Before the project's first commit there is nothing to compare with.
`jadpo check` then passes, and prints the same thing as a notice that
names the acceptance to add:

```text
1 decision about the app as it stands
  connection `couriers` keeps `User.email` after a person is erased: `AcmeCouriers.v1` declares no `erasure:`. An acceptance listing `couriers: ErasureNotPossible.data_stays` allows it (refused from the next change)
    app.jadpo:9
```

## How to fix it

The question is whether the change should happen at all.

**If it shouldn't**, put back what it removed: `Book.author` in
`BookView`'s `pick:`, and `author: book.author` in what `add_book`
returns. Then rewrite the API record and check again:

```sh
jadpo api update
jadpo check
```

The API record matches the default branch's again, so there is nothing
to accept and the check passes.

**If it should**, that is your user's decision. An agent stops and asks
them, saying what the change allows and for whom, and never writes an
acceptance on its own.

A general go-ahead isn't agreement. The user has to agree to this
change, either in their answer or in a request that asked in so many
words for what it does. Then the agent drafts the acceptance:

```sh
jadpo acceptance new remove_book_author
```

```text
Wrote acceptances/20261020T1400_remove_book_author.jadpo
    main.BookView.author  ApiChange.output_field_removed

decision: 1 change waits for a person's reason
 --> acceptances/20261020T1400_remove_book_author.jadpo:1
  next: Write your user's own words agreeing to these changes on a `///` line above `acceptance`, with who said them and where; without their agreement, stop and ask them. (human)
```

The draft lists every change this branch makes that needs a person, each
as `subject: Kind.change`. `jadpo check` still fails, now with
[`acceptance.no_reason`](../errors/acceptance.no_reason.md), until the
`///` line above `acceptance` gives the reason.

The reason is the user's own words agreeing to the change, with who said
them and where, such as
`/// Ana Ruiz (catalogue owner), in chat on 2026-10-20: "No client reads a book's author."`
The agent writes what they said, never a reason of its own.

An entry for a field copy (`PolicyChange.field_copied`) names one field
and where it goes. When a field only decides whether an action refuses,
such as `customer.blocked` before `reject CustomerBlocked`, one entry is
enough. It names the field and the failure,
`"desk.Customer.blocked -> desk.CustomerBlocked"`, and you don't add one
for each field the action stores ([What else shows a
field](../language/09-policy.md#what-else-shows-a-field)).

Once the reason is written, `jadpo check` passes. The acceptance is
committed with the change, and the pull request's review is where an
owner of `acceptances/` approves it. Once merged, it is history.

**If a provider can erase what its connection receives**, its package declares
the call, and the connection names the field holding the person's key:

```text
// shared/providers/acme_couriers/v1/provider.jadpo
provider {
    ...
    erasure: {
        call: customers.delete
        by: CustomerId
    }
}

// app.jadpo
couriers: {
    package: AcmeCouriers.v1
    erasure: {
        key: User.couriers_customer_id
    }
}
```

The connection can then erase its copy, so it needs no acceptance
([Erasure at providers](../language/15-personal-data.md#erasure-at-providers)).

**If the data has to stay at the provider**, and your user agrees, draft the
acceptance for them to say why on its `///` line:

```sh
jadpo acceptance new invoices_at_couriers
```

Once merged it goes on allowing it, and removing the file brings the error
back.

## Related

- [Acceptances](../language/18-records-and-manifest.md#acceptances)
- [The public API record](../language/07-http.md#the-public-api-record)
- [Review and sign-off](../language/14-tooling.md#review-and-sign-off)
- [`jadpo acceptance new`](../language/14-tooling.md#jadpo-acceptance-new)
- [Approve a risky change](../guides/09-get-a-sign-off.md)
