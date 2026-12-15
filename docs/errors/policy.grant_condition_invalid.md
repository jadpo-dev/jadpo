# `policy.grant_condition_invalid`

A grant's `when:` tests something other than the record's own fields.

## Why Jadpo refuses it

A `when:` lets an entry in a grant list in only while the record's own
fields say so, such as a shopping list that is for the whole household.
Jadpo adds the condition to the `WHERE` of every statement that reads or
changes those records, beside the entry it narrows, so it can test only
the record the statement reaches.

A parameter isn't there when a query lists records, and the caller is
already who the entry names. Another record's fields belong to that
record's own policy: whoever may read a record you point at is let in by
naming that record's grant, not by testing its fields.

## What it looks like

An item tests the field of the list it is on:

```jadpo check project=e-grant-condition-invalid expect=policy.grant_condition_invalid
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

type Sharing = Enum {
    household
    chosen
}

entity ShoppingList {
    id: Uuid
    owner_id: Person.id {
        on_delete: OnDelete.cascade
    }
    sharing: Sharing

    policy: {
        create: [owner_id]
        read: [owner_id, Access.authenticated(when: sharing == Sharing.household)]
    }
}

entity Item {
    id: Uuid
    list_id: ShoppingList.id {
        on_delete: OnDelete.cascade
    }

    policy: {
        read: [Access.authenticated(when: ShoppingList.sharing == Sharing.household)]
    }
}
```

```text output
error: `ShoppingList.sharing == Sharing.household` isn't a condition a grant can use
 --> main.jadpo:47:43
   |
47 |         read: [Access.authenticated(when: ShoppingList.sharing == Sharing.household)]
   |                                           ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ not a test of the record's own fields
  reason: A grant's `when:` tests `Item`'s own fields, never a parameter, the caller or another record, so it joins every statement's `WHERE` beside the grant it narrows. Whoever may read another record is let in by naming that record's grant: `<Entity>.read(<reference>)`.
  next: Compare a field of `Item` (agent)
  rule: policy.grant_condition_invalid
  help: https://jadpo.dev/docs/errors/policy.grant_condition_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the condition is about another record**, name that record's grant.
`ShoppingList.read(list_id)` lets in whoever may read the item's list,
whatever its own `read:` says, its `when:` included:

```jadpo fragment
    policy: {
        read: [ShoppingList.read(list_id)]
    }
```

```jadpo check project=e-grant-condition-invalid-fix hidden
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

type Sharing = Enum {
    household
    chosen
}

entity ShoppingList {
    id: Uuid
    owner_id: Person.id {
        on_delete: OnDelete.cascade
    }
    sharing: Sharing

    policy: {
        create: [owner_id]
        read: [owner_id, Access.authenticated(when: sharing == Sharing.household)]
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
```

The item is now read by the list's owner, and by anyone signed in while
the list is for the household.

**If the condition is about the record itself**, name its field bare, as a
lifecycle's `visible:` does, `sharing` and not `ShoppingList.sharing`:

```jadpo fragment
        read: [owner_id, Access.authenticated(when: sharing == Sharing.household)]
```

```jadpo check project=e-grant-condition-invalid-own hidden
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

type Sharing = Enum {
    household
    chosen
}

entity ShoppingList {
    id: Uuid
    owner_id: Person.id {
        on_delete: OnDelete.cascade
    }
    sharing: Sharing

    policy: {
        create: [owner_id]
        read: [owner_id, Access.authenticated(when: sharing == Sharing.household)]
    }
}
```

The list is now read by its owner, and by anyone signed in while its own
`sharing` is `Sharing.household`.

## Related

- [An entry that holds only while the record says so](../language/09-policy.md#an-entry-that-holds-only-while-the-record-says-so)
- [Another record's grant](../language/09-policy.md#another-records-grant)
- [Readers chosen per record](../language/09-policy.md#readers-chosen-per-record)
