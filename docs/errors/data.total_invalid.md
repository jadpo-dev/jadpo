# `data.total_invalid`

A field's `total:` isn't a count or a sum of another entity's records that refer to its own, kept in the same domain and database.

## Why Jadpo refuses it

The database keeps a total, in the same statement as each write to the
records it counts. That limits what a total can be:

- It counts the records of another entity that refer to its own record,
  through a reference typed `<Entity>.id`. Both are in the same database
  and domain.
- A condition on those records is written like a lifecycle's `when:`. It
  tests only their own stored fields, never the time, and only in ways
  SQL tests exactly as Jadpo does.
- No write ever sets a total, so it takes no setting that is about
  writing it.
- A total with a bound reads no field that erasure, retention or a
  deleted reference clears. Clearing one could take the total past its
  bound, with nothing to refuse it.

Here a story counts its cheers through the cheer's reference to its
reader, which doesn't name the story.

## What it looks like

main.jadpo:

```jadpo check project=e-total-invalid expect=data.total_invalid
type CheerCount = Int {
    min: 0
}

entity Reader {
    id: Uuid
}

entity Story {
    id: Uuid
    cheers: CheerCount {
        total: count(Cheer.reader_id)
    }
}

entity Cheer {
    id: Uuid
    story_id: Story.id {
        on_delete: OnDelete.cascade
    }
    reader_id: Reader.id {
        on_delete: OnDelete.cascade
    }
}
```

```text output
error: `Cheer.reader_id` doesn't refer to `Story`
 --> main.jadpo:12:22
   |
12 |         total: count(Cheer.reader_id)
   |                      ^^^^^^^^^^^^^^^ refers to `Reader`, not to `Story`
  reason: `Story.cheers` counts the records that refer to its own record, so it names a reference to `Story`, a field typed `Story.id`; `Cheer.reader_id` refers to `Reader`.
  next: Name a reference of `Cheer` typed `Story.id` (agent)
  rule: data.total_invalid
  help: https://jadpo.dev/docs/errors/data.total_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the story counts the cheers given to it**, count them through the
cheer's reference to the story. `main.jadpo` becomes:

```jadpo check project=e-total-invalid-fix
type CheerCount = Int {
    min: 0
}

entity Reader {
    id: Uuid
}

entity Story {
    id: Uuid
    cheers: CheerCount {
        total: count(Cheer.story_id)
    }
}

entity Cheer {
    id: Uuid
    story_id: Story.id {
        on_delete: OnDelete.cascade
    }
    reader_id: Reader.id {
        on_delete: OnDelete.cascade
    }
}
```

Each story now holds how many cheers name it, kept as cheers are added,
moved and removed.

**If the reader counts the cheers they gave**, keep the total on
`Reader` instead. `main.jadpo` becomes:

```jadpo check project=e-total-invalid-fix-2
type CheerCount = Int {
    min: 0
}

entity Reader {
    id: Uuid
    cheers_given: CheerCount {
        total: count(Cheer.reader_id)
    }
}

entity Story {
    id: Uuid
}

entity Cheer {
    id: Uuid
    story_id: Story.id {
        on_delete: OnDelete.cascade
    }
    reader_id: Reader.id {
        on_delete: OnDelete.cascade
    }
}
```

Each reader now holds how many cheers they gave. A count kept apart from
what it counts, in another database or domain, or on an entity in Redis,
is an event's and a subscriber's counter instead.

## Related

- [Totals the runtime keeps](../language/05-data.md#totals-the-runtime-keeps)
- [`data.total_type`](../errors/data.total_type.md)
