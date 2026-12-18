# `tools.item_invalid`

A `tools` declaration holds an item it doesn't take or gives one twice, or its `actions:` isn't a list of names.

## Why Jadpo refuses it

Everything an agent learns about a tool comes from its action: its name,
its `///` comment, its parameters and the failures it declares. So a
`tools` declaration only says which actions are tools and which API serves
them. A title or a description written beside the action would drift from
it, and an agent would be told something the action doesn't do.

## What it looks like

```jadpo check project=e-tools-item-invalid file=config.jadpo hidden
config {
    browser_origin: Url {
        test: "https://memos.example"
    }
    field_encryption_key: EncryptionKey
    oauth_issuer: Url {
        test: "https://memos.example"
    }
}
```

```jadpo check project=e-tools-item-invalid file=app.jadpo hidden
use memos/entities { Member }

application {
    field_encryption_key: config.field_encryption_key
}

principal {
    user: {
        subject: Member.handle
    }
}
```

```jadpo check project=e-tools-item-invalid file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "memo_session"
        origin: config.browser_origin
    }
    oauth_provider: {
        issuer: config.oauth_issuer
        consent: "/oauth/consent"
        scopes: {
            memos: {
                token: "memos"
                description: "Keep memos for you"
            }
        }
    }
}
```

```jadpo check project=e-tools-item-invalid file=policy.jadpo hidden
use memos

policy {
    actions: {
        memos.add_memo: [Access.authenticated]
    }
}
```

```jadpo check project=e-tools-item-invalid file=domains/memos/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-tools-item-invalid file=domains/memos/types/memo.jadpo hidden
/// A memo's text.
type Memo = Text {
    max_length: 200
}
```

```jadpo check project=e-tools-item-invalid file=domains/memos/types/new_memo.jadpo hidden
use memos/types { Memo }

/// A memo to keep.
type NewMemo = Input {
    text: Memo
}
```

```jadpo check project=e-tools-item-invalid file=domains/memos/types/memo_view.jadpo hidden
use memos/types { Memo }

/// A memo as it was kept.
type MemoView = Output {
    text: Memo
}
```

```jadpo check project=e-tools-item-invalid file=domains/memos/actions/add_memo.jadpo hidden
use memos/types { MemoView, NewMemo }

/// Keeps a memo.
action add_memo(input: NewMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}
```

```jadpo check project=e-tools-item-invalid file=domains/memos/entities/member.jadpo hidden migrate=initial
use memos/types { Handle }

/// Someone who keeps memos.
entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
    }
}
```

`domains/memos/tools/memo_tools.jadpo`:

```jadpo check project=e-tools-item-invalid file=domains/memos/tools/memo_tools.jadpo expect=tools.item_invalid
use memos/actions { add_memo }

/// Memos an agent keeps for the member who signed it in.
tools MemoTools {
    actions: [add_memo]
    title: "Memos"
}
```

```text output
error: A `tools` declaration doesn't take `title`
 --> domains/memos/tools/memo_tools.jadpo:6:5
  |
6 |     title: "Memos"
  |     ^^^^^ not an item of `tools`
  reason: A `tools` declaration holds `actions:`, the actions and queries its API serves as tools, and `api:`, the API that serves them; each tool is described by its action, so nothing else is written.
  next: Remove `title` (agent)
  rule: tools.item_invalid
  help: https://jadpo.dev/docs/errors/tools.item_invalid

check failed: 1 error, 11 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If it describes a tool**, remove it, and put what it said in the action's
`///` comment, which is the tool's description, or the declaration's, which
describes the server:

```jadpo check project=e-tools-item-invalid-fixed file=config.jadpo hidden
config {
    browser_origin: Url {
        test: "https://memos.example"
    }
    field_encryption_key: EncryptionKey
    oauth_issuer: Url {
        test: "https://memos.example"
    }
}
```

```jadpo check project=e-tools-item-invalid-fixed file=app.jadpo hidden
use memos/entities { Member }

application {
    field_encryption_key: config.field_encryption_key
}

principal {
    user: {
        subject: Member.handle
    }
}
```

```jadpo check project=e-tools-item-invalid-fixed file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "memo_session"
        origin: config.browser_origin
    }
    oauth_provider: {
        issuer: config.oauth_issuer
        consent: "/oauth/consent"
        scopes: {
            memos: {
                token: "memos"
                description: "Keep memos for you"
            }
        }
    }
}
```

```jadpo check project=e-tools-item-invalid-fixed file=policy.jadpo hidden
use memos

policy {
    actions: {
        memos.add_memo: [Access.authenticated]
    }
}
```

```jadpo check project=e-tools-item-invalid-fixed file=domains/memos/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-tools-item-invalid-fixed file=domains/memos/types/memo.jadpo hidden
/// A memo's text.
type Memo = Text {
    max_length: 200
}
```

```jadpo check project=e-tools-item-invalid-fixed file=domains/memos/types/new_memo.jadpo hidden
use memos/types { Memo }

/// A memo to keep.
type NewMemo = Input {
    text: Memo
}
```

```jadpo check project=e-tools-item-invalid-fixed file=domains/memos/types/memo_view.jadpo hidden
use memos/types { Memo }

/// A memo as it was kept.
type MemoView = Output {
    text: Memo
}
```

```jadpo check project=e-tools-item-invalid-fixed file=domains/memos/actions/add_memo.jadpo hidden
use memos/types { MemoView, NewMemo }

/// Keeps a memo.
action add_memo(input: NewMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}
```

```jadpo check project=e-tools-item-invalid-fixed file=domains/memos/entities/member.jadpo hidden migrate=initial
use memos/types { Handle }

/// Someone who keeps memos.
entity Member {
    id: Uuid
    handle: Handle {
        unique: true
    }

    policy: {
        read: [id]
    }
}
```

`domains/memos/tools/memo_tools.jadpo`:

```jadpo check project=e-tools-item-invalid-fixed file=domains/memos/tools/memo_tools.jadpo
use memos/actions { add_memo }

/// Memos an agent keeps for the member who signed it in.
tools MemoTools {
    actions: [add_memo]
}
```

The agent sees `add_memo` described as its action's comment says.

## Related

- [Actions as tools for agents](../language/07-http.md#actions-as-tools-for-agents)
