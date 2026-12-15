# `tools.api_invalid`

A `tools` declaration names an API that isn't declared, or names none while the app declares several.

## Why Jadpo refuses it

Each API serves its tools at its own `<prefix>/mcp`, so an agent signs in
to one endpoint and sees the tools it serves. With one API there is only
one place for them; with more, the declaration names its API, so where an
agent finds a tool is written down rather than guessed.

## What it looks like

```jadpo check project=e-tools-api-invalid file=config.jadpo hidden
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

```jadpo check project=e-tools-api-invalid file=app.jadpo hidden
use memos/entities { Member }

application {
    field_encryption_key: config.field_encryption_key
    apis: {
        main: {
            prefix: /
        }
        agents: {
            prefix: /agents
        }
    }
}

principal {
    user: {
        subject: Member.handle
    }
}
```

```jadpo check project=e-tools-api-invalid file=authentication.jadpo hidden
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

```jadpo check project=e-tools-api-invalid file=policy.jadpo hidden
use memos

policy {
    actions: {
        memos.add_memo: [Access.authenticated]
    }
}
```

```jadpo check project=e-tools-api-invalid file=domains/memos/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-tools-api-invalid file=domains/memos/types/memo.jadpo hidden
/// A memo's text.
type Memo = Text {
    max_length: 200
}
```

```jadpo check project=e-tools-api-invalid file=domains/memos/types/new_memo.jadpo hidden
use memos/types { Memo }

/// A memo to keep.
type NewMemo = Input {
    text: Memo
}
```

```jadpo check project=e-tools-api-invalid file=domains/memos/types/memo_view.jadpo hidden
use memos/types { Memo }

/// A memo as it was kept.
type MemoView = Output {
    text: Memo
}
```

```jadpo check project=e-tools-api-invalid file=domains/memos/actions/add_memo.jadpo hidden
use memos/types { MemoView, NewMemo }

/// Keeps a memo.
action add_memo(input: NewMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}
```

```jadpo check project=e-tools-api-invalid file=domains/memos/entities/member.jadpo hidden migrate=initial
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

```jadpo check project=e-tools-api-invalid file=domains/memos/tools/memo_tools.jadpo expect=tools.api_invalid
use memos/actions { add_memo }

/// Memos an agent keeps for the member who signed it in.
tools MemoTools {
    actions: [add_memo]
}
```

```text output
error: `MemoTools` doesn't say which API serves its tools
 --> domains/memos/tools/memo_tools.jadpo:4:7
  |
4 | tools MemoTools {
  |       ^^^^^^^^^ no `api:`
  reason: `app.jadpo` declares `agents` and `main`, and each serves its tools at its own `<prefix>/mcp`, so a `tools` declaration names its API when there is more than one.
  next: Add `api: <name>`, naming the API whose agents call these tools (agent)
  rule: tools.api_invalid
  help: https://jadpo.dev/docs/errors/tools.api_invalid

check failed: 1 error, 11 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the app declares several APIs**, name the one whose agents call these
tools:

```jadpo check project=e-tools-api-invalid-fixed file=config.jadpo hidden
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

```jadpo check project=e-tools-api-invalid-fixed file=app.jadpo hidden
use memos/entities { Member }

application {
    field_encryption_key: config.field_encryption_key
    apis: {
        main: {
            prefix: /
        }
        agents: {
            prefix: /agents
        }
    }
}

principal {
    user: {
        subject: Member.handle
    }
}
```

```jadpo check project=e-tools-api-invalid-fixed file=authentication.jadpo hidden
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

```jadpo check project=e-tools-api-invalid-fixed file=policy.jadpo hidden
use memos

policy {
    actions: {
        memos.add_memo: [Access.authenticated]
    }
}
```

```jadpo check project=e-tools-api-invalid-fixed file=domains/memos/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-tools-api-invalid-fixed file=domains/memos/types/memo.jadpo hidden
/// A memo's text.
type Memo = Text {
    max_length: 200
}
```

```jadpo check project=e-tools-api-invalid-fixed file=domains/memos/types/new_memo.jadpo hidden
use memos/types { Memo }

/// A memo to keep.
type NewMemo = Input {
    text: Memo
}
```

```jadpo check project=e-tools-api-invalid-fixed file=domains/memos/types/memo_view.jadpo hidden
use memos/types { Memo }

/// A memo as it was kept.
type MemoView = Output {
    text: Memo
}
```

```jadpo check project=e-tools-api-invalid-fixed file=domains/memos/actions/add_memo.jadpo hidden
use memos/types { MemoView, NewMemo }

/// Keeps a memo.
action add_memo(input: NewMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}
```

```jadpo check project=e-tools-api-invalid-fixed file=domains/memos/entities/member.jadpo hidden migrate=initial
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

```jadpo check project=e-tools-api-invalid-fixed file=domains/memos/tools/memo_tools.jadpo
use memos/actions { add_memo }

/// Memos an agent keeps for the member who signed it in.
tools MemoTools {
    api: agents
    actions: [add_memo]
}
```

The tools are served at `/agents/mcp`.

## Related

- [Actions as tools for agents](../language/07-http.md#actions-as-tools-for-agents)
