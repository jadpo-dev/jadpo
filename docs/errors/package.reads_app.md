# `package.reads_app`

A package's code reaches out of the package, to `shared/`, a domain, a root file or another package the app installs.

## Why Jadpo refuses it

A package is code many apps install, so it has to mean the same in each
of them. Code that read the app's `shared/` folder, a domain or another
installed package would compile against whatever that app happens to
hold. The verifier checks a package with no app at all, so it would be
checking something no app runs. The app's own integration in
`shared/providers/` is held to the same rule, so it can be published
unchanged.

## What it looks like

`Booking`, in the app's own integration, uses a type from the app's
`shared/types/`:

```jadpo check project=p71-reads-app file=app.jadpo hidden
application {}
```

```jadpo check project=p71-reads-app file=shared/types/parcel_label.jadpo hidden
/// The words printed on a parcel's label.
type ParcelLabel = Text {
    max_length: 40
}
```

```jadpo check project=p71-reads-app file=shared/providers/acme_couriers/v1/package.jadpo hidden
/// Acme Couriers' booking API.
package AcmeCouriers.v1 {
    licence: Licence.mit
    jadpo: "1.0"
}
```

`shared/providers/acme_couriers/v1/types/booking.jadpo`:

```jadpo check project=p71-reads-app file=shared/providers/acme_couriers/v1/types/booking.jadpo expect=package.reads_app
use shared/types { ParcelLabel }

/// What booking a collection takes.
public type Booking = Object {
    label: ParcelLabel
}
```

```text output
error: `use shared/types` reads the app, outside package `AcmeCouriers`
 --> shared/providers/acme_couriers/v1/types/booking.jadpo:1:5
  |
1 | use shared/types { ParcelLabel }
  |     ^^^^^^^^^^^^ outside the package
  reason: A package reads only its own code, which it writes bare with no `use` line, so it means the same in every app that installs it, and the verifier, which checks it with no app, checks what each app runs. `shared/types` belongs to the app, not to `shared/providers/acme_couriers/v1`.
  next: Remove the line, and declare what the package needs in its own folders; a value of the app's comes in as an argument of one of the package's types (agent)
  rule: package.reads_app
  help: https://jadpo.dev/docs/errors/package.reads_app

check failed: 1 error, 4 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

The line is reported once, so `ParcelLabel`, which it brought in, isn't
reported again. These are refused the same way:

- a `use` line naming a domain, a root file or another package
- a name only the app declares, written with no `use` line
- a name written through another installed package, because packages
  have no dependencies and can't count on another being there

## How to fix it

**If the package needs a type like the app's**, declare its own in its
folders, where its code names it bare, with no `use` line:

```jadpo check project=p71-reads-app-fix file=shared/providers/acme_couriers/v1/types/label.jadpo
/// The words Acme prints on a parcel's label.
public type Label = Text {
    max_length: 40
}
```

```jadpo check project=p71-reads-app-fix file=shared/providers/acme_couriers/v1/types/booking.jadpo
/// What booking a collection takes.
public type Booking = Object {
    label: Label
}
```

```jadpo check project=p71-reads-app-fix file=app.jadpo hidden
application {}
```

```jadpo check project=p71-reads-app-fix file=shared/providers/acme_couriers/v1/package.jadpo hidden
/// Acme Couriers' booking API.
package AcmeCouriers.v1 {
    licence: Licence.mit
    jadpo: "1.0"
}
```

The app's own value reaches the package as an argument of the package's
type, `AcmeCouriers.Label`, which the app builds from its `ParcelLabel` where
it calls the package.

## Related

- [What package code may do](../language/11-integrations.md#what-package-code-may-do)
- [What is public](../language/11-integrations.md#what-is-public)
