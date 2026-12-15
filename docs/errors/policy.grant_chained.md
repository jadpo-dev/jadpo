# `policy.grant_chained`

A grant goes through another record whose own grants go through a record of their own, a second hop.

## Why Jadpo refuses it

An entry such as `Item.read(item_id)` lets in whoever passes another
record's own grant list. It goes one hop: the entity it names holds no
such entry itself. So who may reach a record is always written on it or on
the one record beside it, and someone reviewing it reads two policies, not
a chain of them that could grow with every change.

Naming the record's own entity, `Folder.read(parent_id)`, is the same
chain: it follows the reference again from each record it reaches.

## What it looks like

A note names its item's grant, and the item names its list's:

```jadpo check project=e-grant-chained expect=policy.grant_chained
type Handle = Text {
    max_length: 40
}

entity Person {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
    }
}

principal {
    user: {
        subject: Person.handle
    }
}

entity ShoppingList {
    id: Uuid
    owner_id: Person.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        create: [owner_id]
        read: [owner_id]
    }
}

entity Item {
    id: Uuid
    list_id: ShoppingList.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        read: [ShoppingList.read(list_id)]
    }
}

entity Note {
    id: Uuid
    item_id: Item.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        read: [Item.read(item_id)]
    }
}
```

```text output
error: `Item.read(item_id)` goes through `Item`, whose own grants go through another record
 --> main.jadpo:52:16
   |
52 |         read: [Item.read(item_id)]
   |                ^^^^^^^^^^^^^^^^^^ a second hop
  reason: An entry naming another record's grant goes one hop: whoever may read the `Item` `Note` reaches. `Item`'s policy names `ShoppingList.read(list_id)`, a hop of its own, and following both would make who may reach a `Note` depend on records two steps away, which a reader of `Note`'s policy can't see.
  next: Name the people `Item`'s grant names directly in `Note`'s policy, or give `Note` its own reference to the record `Item` goes through (agent)
  rule: policy.grant_chained
  help: https://jadpo.dev/docs/errors/policy.grant_chained

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If a record two steps away decides who may read**, give the record its
own reference to it, and name that record's grant through it. The note
keeps the list it belongs to:

```jadpo fragment
entity Note {
    id: Uuid
    item_id: Item.id {
        on_delete: OnDelete.cascade
    }
    list_id: ShoppingList.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        read: [ShoppingList.read(list_id)]
    }
}
```

```jadpo check project=e-grant-chained-fix hidden
type Handle = Text {
    max_length: 40
}

entity Person {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
    }
}

principal {
    user: {
        subject: Person.handle
    }
}

entity ShoppingList {
    id: Uuid
    owner_id: Person.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        create: [owner_id]
        read: [owner_id]
    }
}

entity Item {
    id: Uuid
    list_id: ShoppingList.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        read: [ShoppingList.read(list_id)]
    }
}

entity Note {
    id: Uuid
    item_id: Item.id {
        on_delete: OnDelete.cascade
    }
    list_id: ShoppingList.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        read: [ShoppingList.read(list_id)]
    }
}
```

The note is now read by whoever may read its list, one hop away.

**Or name the people directly**, such as the list's owner held on the note
itself as a user field.

## Related

- [Another record's grant](../language/09-policy.md#another-records-grant)
- [Readers chosen per record](../language/09-policy.md#readers-chosen-per-record)
