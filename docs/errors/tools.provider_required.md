# `tools.provider_required`

An app serves tools but doesn't act as an OAuth provider, which is how an agent signs in.

## Why Jadpo refuses it

MCP's authorization is OAuth: an agent signs in to an app's MCP endpoint as
an OAuth client, and the person it acts for approves it on the app's
consent page, with the scopes the app declares. So an app that serves tools
acts as an OAuth provider, and its tools are called only by someone who
signed in and agreed to it.

## What it looks like

```jadpo check project=e-tools-provider-required file=config.jadpo hidden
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

```jadpo check project=e-tools-provider-required file=app.jadpo hidden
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

```jadpo check project=e-tools-provider-required file=policy.jadpo hidden
use memos

policy {
    actions: {
        memos.add_memo: [Access.authenticated]
    }
}
```

```jadpo check project=e-tools-provider-required file=domains/memos/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-tools-provider-required file=domains/memos/types/memo.jadpo hidden
/// A memo's text.
type Memo = Text {
    max_length: 200
}
```

```jadpo check project=e-tools-provider-required file=domains/memos/types/new_memo.jadpo hidden
use memos/types { Memo }

/// A memo to keep.
type NewMemo = Input {
    text: Memo
}
```

```jadpo check project=e-tools-provider-required file=domains/memos/types/memo_view.jadpo hidden
use memos/types { Memo }

/// A memo as it was kept.
type MemoView = Output {
    text: Memo
}
```

```jadpo check project=e-tools-provider-required file=domains/memos/actions/add_memo.jadpo hidden
use memos/types { MemoView, NewMemo }

/// Keeps a memo.
action add_memo(input: NewMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}
```

```jadpo check project=e-tools-provider-required file=domains/memos/entities/member.jadpo hidden migrate=initial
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

```jadpo check project=e-tools-provider-required file=domains/memos/tools/memo_tools.jadpo expect=tools.provider_required
use memos/actions { add_memo }

/// Memos an agent keeps for the member who signed it in.
tools MemoTools {
    actions: [add_memo]
}
```

```text output
error: The app serves tools but doesn't act as an OAuth provider
 --> domains/memos/tools/memo_tools.jadpo:4:7
  |
4 | tools MemoTools {
  |       ^^^^^^^^^ tools need an OAuth provider
  reason: An agent signs in to an app's MCP endpoint as an OAuth client the person allows, as MCP's authorization says, so the app acts as an OAuth provider, with its consent page and scopes.
  next: Add `oauth_provider:` to `authentication.jadpo`, with its `issuer:`, `consent:` page and `scopes:` (agent)
  rule: tools.provider_required
  help: https://jadpo.dev/docs/errors/tools.provider_required

check failed: 1 error, 10 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the app should serve tools**, declare `oauth_provider:` in
`authentication.jadpo`, with the issuer its tokens name, the consent page
and the scopes an agent may ask for:

```jadpo check project=e-tools-provider-required-fixed file=authentication.jadpo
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

```jadpo check project=e-tools-provider-required-fixed file=config.jadpo hidden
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

```jadpo check project=e-tools-provider-required-fixed file=app.jadpo hidden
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

```jadpo check project=e-tools-provider-required-fixed file=policy.jadpo hidden
use memos

policy {
    actions: {
        memos.add_memo: [Access.authenticated]
    }
}
```

```jadpo check project=e-tools-provider-required-fixed file=domains/memos/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-tools-provider-required-fixed file=domains/memos/types/memo.jadpo hidden
/// A memo's text.
type Memo = Text {
    max_length: 200
}
```

```jadpo check project=e-tools-provider-required-fixed file=domains/memos/types/new_memo.jadpo hidden
use memos/types { Memo }

/// A memo to keep.
type NewMemo = Input {
    text: Memo
}
```

```jadpo check project=e-tools-provider-required-fixed file=domains/memos/types/memo_view.jadpo hidden
use memos/types { Memo }

/// A memo as it was kept.
type MemoView = Output {
    text: Memo
}
```

```jadpo check project=e-tools-provider-required-fixed file=domains/memos/actions/add_memo.jadpo hidden
use memos/types { MemoView, NewMemo }

/// Keeps a memo.
action add_memo(input: NewMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}
```

```jadpo check project=e-tools-provider-required-fixed file=domains/memos/entities/member.jadpo hidden migrate=initial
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

```jadpo check project=e-tools-provider-required-fixed file=domains/memos/tools/memo_tools.jadpo
use memos/actions { add_memo }

/// Memos an agent keeps for the member who signed it in.
tools MemoTools {
    actions: [add_memo]
}
```

An agent now signs in through the app's own consent page
([Acting as an OAuth provider](../language/08-identity.md#acting-as-an-oauth-provider)).

## Related

- [Actions as tools for agents](../language/07-http.md#actions-as-tools-for-agents)
