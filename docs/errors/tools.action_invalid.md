# `tools.action_invalid`

A `tools` declaration lists something that isn't an action or a query, lists one twice, or lists one another `tools` declaration of its API serves.

## Why Jadpo refuses it

A tool runs a named action, or a query, as a route does, and an agent calls
it by that name. A function has no transaction or policy of its own, so it
is called from an action rather than served; and a name served twice would
leave an agent two tools it can't tell apart.

## What it looks like

```jadpo check project=e-tools-action-invalid file=config.jadpo hidden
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

```jadpo check project=e-tools-action-invalid file=app.jadpo hidden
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

```jadpo check project=e-tools-action-invalid file=authentication.jadpo hidden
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

```jadpo check project=e-tools-action-invalid file=policy.jadpo hidden
use memos

policy {
    actions: {
        memos.add_memo: [Access.authenticated]
    }
}
```

```jadpo check project=e-tools-action-invalid file=domains/memos/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-tools-action-invalid file=domains/memos/types/memo.jadpo hidden
/// A memo's text.
type Memo = Text {
    max_length: 200
}
```

```jadpo check project=e-tools-action-invalid file=domains/memos/types/new_memo.jadpo hidden
use memos/types { Memo }

/// A memo to keep.
type NewMemo = Input {
    text: Memo
}
```

```jadpo check project=e-tools-action-invalid file=domains/memos/types/memo_view.jadpo hidden
use memos/types { Memo }

/// A memo as it was kept.
type MemoView = Output {
    text: Memo
}
```

```jadpo check project=e-tools-action-invalid file=domains/memos/actions/add_memo.jadpo hidden
use memos/types { MemoView, NewMemo }

/// Keeps a memo.
action add_memo(input: NewMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}
```

```jadpo check project=e-tools-action-invalid file=domains/memos/entities/member.jadpo hidden migrate=initial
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

```jadpo check project=e-tools-action-invalid file=domains/memos/tools/memo_tools.jadpo expect=tools.action_invalid
use memos/actions { add_memo }

/// Memos an agent keeps for the member who signed it in.
tools MemoTools {
    actions: [add_memo, add_memo]
}
```

```text output
error: `add_memo` is listed twice
 --> domains/memos/tools/memo_tools.jadpo:5:25
  |
5 |     actions: [add_memo, add_memo]
  |                         ^^^^^^^^ listed again
  |               -------- first listed here
  reason: An agent calls a tool by its action's name, so each action is listed once.
  next: Remove one `add_memo` (agent)
  rule: tools.action_invalid
  help: https://jadpo.dev/docs/errors/tools.action_invalid

check failed: 1 error, 11 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If an action is listed twice**, list it once:

```jadpo check project=e-tools-action-invalid-fixed file=config.jadpo hidden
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

```jadpo check project=e-tools-action-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-tools-action-invalid-fixed file=authentication.jadpo hidden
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

```jadpo check project=e-tools-action-invalid-fixed file=policy.jadpo hidden
use memos

policy {
    actions: {
        memos.add_memo: [Access.authenticated]
    }
}
```

```jadpo check project=e-tools-action-invalid-fixed file=domains/memos/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-tools-action-invalid-fixed file=domains/memos/types/memo.jadpo hidden
/// A memo's text.
type Memo = Text {
    max_length: 200
}
```

```jadpo check project=e-tools-action-invalid-fixed file=domains/memos/types/new_memo.jadpo hidden
use memos/types { Memo }

/// A memo to keep.
type NewMemo = Input {
    text: Memo
}
```

```jadpo check project=e-tools-action-invalid-fixed file=domains/memos/types/memo_view.jadpo hidden
use memos/types { Memo }

/// A memo as it was kept.
type MemoView = Output {
    text: Memo
}
```

```jadpo check project=e-tools-action-invalid-fixed file=domains/memos/actions/add_memo.jadpo hidden
use memos/types { MemoView, NewMemo }

/// Keeps a memo.
action add_memo(input: NewMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}
```

```jadpo check project=e-tools-action-invalid-fixed file=domains/memos/entities/member.jadpo hidden migrate=initial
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

```jadpo check project=e-tools-action-invalid-fixed file=domains/memos/tools/memo_tools.jadpo
use memos/actions { add_memo }

/// Memos an agent keeps for the member who signed it in.
tools MemoTools {
    actions: [add_memo]
}
```

The API serves one `add_memo` tool.

## Related

- [Actions as tools for agents](../language/07-http.md#actions-as-tools-for-agents)
