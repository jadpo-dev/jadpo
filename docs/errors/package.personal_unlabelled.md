# `package.personal_unlabelled`

A field a provider package sends carries no personal-data label: a category, a standard type that is personal data, or `personal: none`.

## Why Jadpo refuses it

A provider package says, for every field it sends to its provider,
whether the field can hold personal data. An app can then see where its
people's data goes before it calls the package. Each field of a type an
operation sends, however deep, is one of these:

- It has a category, such as `personal: PersonalData.contact`, when it
  holds personal data or may. Free text counts, since it holds whatever
  an app puts in it.
- It has `personal: none` when it never holds any, such as an amount or
  the provider's own id for a product.
- It needs no label when its type is a standard one that is always
  personal data, such as `Email` or `PersonName`.

A field holding an object the package declares needs no label of its
own, because that object's fields carry theirs.

A field with no label says nothing, so nothing could refuse personal data
sent into a field the provider treats as plain. The publishing bar refuses
it, and so does `jadpo check` in an app's own integration, so the package
can be published unchanged. Only you can tell what the provider does with
a field, so it can't be declined: label it. A package you installed is its
publisher's to label, and one published before labels keeps working.

## What it looks like

`reference` says nothing about whether it can hold personal data:

```jadpo check project=pl-unlabelled file=app.jadpo hidden
application {}
```

```jadpo check project=pl-unlabelled file=shared/providers/tidepay/v1/package.jadpo hidden
/// Tidepay's payments API.
package Tidepay.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=pl-unlabelled file=shared/providers/tidepay/v1/provider.jadpo hidden
/// Tidepay's payments API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.tidepay.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=pl-unlabelled file=shared/providers/tidepay/v1/resources/charges.jadpo hidden
public resource charges {
    create: {
        method: HttpMethod.post
        path: "/v1/charges"
        input: ChargeRequest
        changes: true
        source: PackageSource.written
    }
}
```

`shared/providers/tidepay/v1/types/charge_request.jadpo`:

```jadpo check project=pl-unlabelled file=shared/providers/tidepay/v1/types/charge_request.jadpo expect=package.personal_unlabelled
/// A charge to make.
public type ChargeRequest = Object {
    amount: Money {
        personal: none
    }
    reference: Text
    receipt_email: Email
}
```

```text output
error: `ChargeRequest.reference` has no personal-data label
 --> shared/providers/tidepay/v1/types/charge_request.jadpo:6:5
  |
6 |     reference: Text
  |     ^^^^^^^^^ sent by `charges.create` with no label
  reason: Every field a provider package sends says whether it can hold personal data, so an app sees where its people's data goes before it calls the package. `reference` is sent by `charges.create` to https://api.tidepay.example, and says none of the three: a category, `personal: PersonalData.<category>`, when it holds personal data or may, as free text holds whatever an app puts in it; a standard type that is personal data, such as `Email`, which needs no label; or `personal: none` when it never does.
  next: Check what the provider does with `reference`, then label it `personal: PersonalData.<category>`, or `personal: none` if it can never hold personal data (agent)
  rule: package.personal_unlabelled
  help: https://jadpo.dev/docs/errors/package.personal_unlabelled

check failed: 1 error, 5 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If it can hold personal data**, label it with the category it may hold.
A reference the app writes freely may hold a customer's name or address:

```jadpo check project=pl-unlabelled-fix file=app.jadpo hidden
application {}
```

```jadpo check project=pl-unlabelled-fix file=shared/providers/tidepay/v1/package.jadpo hidden
/// Tidepay's payments API.
package Tidepay.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=pl-unlabelled-fix file=shared/providers/tidepay/v1/provider.jadpo hidden
/// Tidepay's payments API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.tidepay.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=pl-unlabelled-fix file=shared/providers/tidepay/v1/resources/charges.jadpo hidden
public resource charges {
    create: {
        method: HttpMethod.post
        path: "/v1/charges"
        input: ChargeRequest
        changes: true
        source: PackageSource.written
    }
}
```

```jadpo check project=pl-unlabelled-fix file=shared/providers/tidepay/v1/types/charge_request.jadpo
/// A charge to make.
public type ChargeRequest = Object {
    amount: Money {
        personal: none
    }
    reference: Text {
        personal: PersonalData.identifying
    }
    receipt_email: Email
}
```

The package's facts now list `reference` as personal data sent to Tidepay,
and an app's report counts whatever it sends there.

**If it never can**, such as an order number the provider gives, label it
`personal: none`, and an app sending personal data there is refused
([`data.personal_into_unmarked`](data.personal_into_unmarked.md)):

```jadpo fragment
    reference: Text {
        personal: none
    }
```

```jadpo check project=pl-unlabelled-none file=shared/providers/tidepay/v1/types/charge_request.jadpo hidden
/// A charge to make.
public type ChargeRequest = Object {
    amount: Money {
        personal: none
    }
    reference: Text {
        personal: none
    }
    receipt_email: Email
}
```

```jadpo check project=pl-unlabelled-none file=app.jadpo hidden
application {}
```

```jadpo check project=pl-unlabelled-none file=shared/providers/tidepay/v1/package.jadpo hidden
/// Tidepay's payments API.
package Tidepay.v1 {
    licence: Licence.proprietary
    jadpo: "1.0"
}
```

```jadpo check project=pl-unlabelled-none file=shared/providers/tidepay/v1/provider.jadpo hidden
/// Tidepay's payments API.
provider {
    protocol: Protocol.json_http
    hosts: {
        live: "https://api.tidepay.example"
    }
    credential: CredentialScheme.bearer
}
```

```jadpo check project=pl-unlabelled-none file=shared/providers/tidepay/v1/resources/charges.jadpo hidden
public resource charges {
    create: {
        method: HttpMethod.post
        path: "/v1/charges"
        input: ChargeRequest
        changes: true
        source: PackageSource.written
    }
}
```

The package's facts list `reference` as never holding personal data, beside
what it sends that does.

## Related

- [What a package sends](../language/15-personal-data.md#what-a-package-sends)
- [`data.personal_into_unmarked`](data.personal_into_unmarked.md)
- [`package.standard_candidate`](package.standard_candidate.md)
