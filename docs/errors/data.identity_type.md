# `data.identity_type`

An entity's `id` isn't a required `Uuid`, has data settings of its own, or is supplied and pins a version other than 7.

## Why Jadpo refuses it

An entity's `id` is the one thing every link to its records is built on,
so it is always a `Uuid`, or a named type built on one, and it always
exists. It is also always unique and generated on create, so there is
nothing for `unique:`, `generated:` or `on_delete:` to add. An `id` a
client makes is a version 7 UUID, so records sort by when they were made
([Ids the client makes](../language/05-data.md#ids-the-client-makes)).

## What it looks like

main.jadpo:

```jadpo check project=e-identity-type expect=data.identity_type
entity Note {
    id: Text
}
```

```text output
error: `Note.id` must be a required `Uuid`
 --> main.jadpo:2:5
  |
2 |     id: Text
  |     ^^ not a `Uuid`
  reason: An entity's `id` is a `Uuid`, or a named type built on one; links between entities are references to it.
  next: Write `id: Uuid` (agent)
  rule: data.identity_type
  help: https://jadpo.dev/docs/errors/data.identity_type

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

An `id` that can be `none` is refused the same way:

```jadpo check project=e-identity-nullable expect=data.identity_type
entity Note {
    id: Uuid?
}
```

```text output
error: `Note.id` must be a required `Uuid`
 --> main.jadpo:2:5
  |
2 |     id: Uuid?
  |     ^^ can be `none`
  reason: An identity always exists, so `id` can't be optional.
  next: Write `id: Uuid` (agent)
  rule: data.identity_type
  help: https://jadpo.dev/docs/errors/data.identity_type

check failed: 1 error, 1 file
```

So is an `id` with data settings:

```jadpo check project=e-identity-settings expect=data.identity_type
entity Note {
    id: Uuid {
        unique: true
    }
}
```

```text output
error: `Note.id` must be a required `Uuid`
 --> main.jadpo:2:5
  |
2 |     id: Uuid {
  |     ^^ has data settings
  reason: `id` is always unique and generated on create, so it takes no `unique:`, `generated:` or `on_delete:`.
  next: Write `id: Uuid` (agent)
  rule: data.identity_type
  help: https://jadpo.dev/docs/errors/data.identity_type

check failed: 1 error, 1 file
```

A supplied `id` whose type pins another version is refused too:

```jadpo check project=e-identity-supplied-version expect=data.identity_type
type NoteId = Uuid {
    version: UuidVersion.v4
}

entity Note {
    id: NoteId {
        supplied: true
    }
}
```

```text output
error: `Note.id` is supplied, so it must be a version 7 `Uuid`
 --> main.jadpo:6:5
  |
6 |     id: NoteId {
  |     ^^ pins version 4
  reason: A supplied `id` is a version 7 UUID, which a client makes from its clock and random bits, so records sort by when they were made; its type can't pin another version.
  next: Write `id: Uuid { supplied: true }` (agent)
  rule: data.identity_type
  help: https://jadpo.dev/docs/errors/data.identity_type

check failed: 1 error, 1 file
```

## How to fix it

**If the field is the record's identity**, write it as a plain `Uuid`:

```jadpo check project=e-identity-type-fix-1
entity Note {
    id: Uuid
}
```

Each new note now gets a generated `id`.

**If you also look records up by a value of your own**, keep that in a
unique field beside `id`:

```jadpo fragment
    code: Text {
        unique: true
    }
```

```jadpo check project=e-identity-type-fix-2 hidden
entity Note {
    id: Uuid
    code: Text {
        unique: true
    }
}
```

`code` now identifies a note to people, and `id` is what other records
refer to.

**If a client makes the `id`**, leave its version to `supplied: true`,
which takes version 7:

```jadpo check project=e-identity-type-fix-3
entity Note {
    id: Uuid {
        supplied: true
    }
}
```

A create may now give each note's `id`, and one that isn't version 7 is
refused when the create runs.

## Related

- [Entities and the `id`](../language/05-data.md#entities-and-the-id)
