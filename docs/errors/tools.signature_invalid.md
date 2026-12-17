# `tools.signature_invalid`

A tool's action takes a parameter an agent can't send, or returns something an agent can't be sent.

## Why Jadpo refuses it

A tool's arguments are its action's parameters, which an agent sends as
JSON, and its answer is what the action returns. So each parameter is what
an `Input` field may hold, and the action returns an `Output`, a list or
page of one, or nothing, as a route's does: the same rules decide what a
client app and an agent may send and see. An agent always acts for the
person who signed it in, so a `Principal` parameter is that person, never a
service.

## What it looks like

```jadpo check project=e-tools-signature-invalid file=config.jadpo hidden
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

```jadpo check project=e-tools-signature-invalid file=app.jadpo hidden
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

```jadpo check project=e-tools-signature-invalid file=authentication.jadpo hidden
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

```jadpo check project=e-tools-signature-invalid file=policy.jadpo hidden
use memos

policy {
    actions: {
        memos.shout: [Access.authenticated]
    }
}
```

```jadpo check project=e-tools-signature-invalid file=domains/memos/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-tools-signature-invalid file=domains/memos/types/memo.jadpo hidden
/// A memo's text.
type Memo = Text {
    max_length: 200
}
```

```jadpo check project=e-tools-signature-invalid file=domains/memos/types/new_memo.jadpo hidden
use memos/types { Memo }

/// A memo to keep.
type NewMemo = Input {
    text: Memo
}
```

```jadpo check project=e-tools-signature-invalid file=domains/memos/actions/shout.jadpo hidden
use memos/types { Memo, NewMemo }

/// Says a memo back.
action shout(input: NewMemo) -> Memo {
    return input.text
}
```

```jadpo check project=e-tools-signature-invalid file=domains/memos/entities/member.jadpo hidden migrate=initial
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

```jadpo check project=e-tools-signature-invalid file=domains/memos/tools/memo_tools.jadpo expect=tools.signature_invalid
use memos/actions { shout }

/// Memos an agent keeps for the member who signed it in.
tools MemoTools {
    actions: [shout]
}
```

```text output
error: An agent can't be sent what `shout` returns, a `Memo`
 --> domains/memos/tools/memo_tools.jadpo:5:15
  |
5 |     actions: [shout]
  |               ^^^^^ returns what isn't an `Output`
  reason: An agent sends each of a tool's arguments as JSON and is sent its result: a parameter is an `Input` type, a scalar, an enum, an `X.id`, or a list or an optional one of those, as a route's input and placeholders are; a `Principal` or `Principal.user` parameter is the person the agent acts for. The result is an `Output`, a `List` or `Page` of one, or nothing, so only fields declared for clients are ever sent.
  next: Return an `Output` with the fields an agent sees from `shout`, or don't list it (agent)
  rule: tools.signature_invalid
  help: https://jadpo.dev/docs/errors/tools.signature_invalid

check failed: 1 error, 10 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the action returns a plain value**, return an `Output` with the fields
the agent should see:

```jadpo check project=e-tools-signature-invalid-fixed file=config.jadpo hidden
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

```jadpo check project=e-tools-signature-invalid-fixed file=app.jadpo hidden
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

```jadpo check project=e-tools-signature-invalid-fixed file=authentication.jadpo hidden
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

```jadpo check project=e-tools-signature-invalid-fixed file=policy.jadpo hidden
use memos

policy {
    actions: {
        memos.shout: [Access.authenticated]
    }
}
```

```jadpo check project=e-tools-signature-invalid-fixed file=domains/memos/types/handle.jadpo hidden
/// A member's name.
type Handle = Text {
    max_length: 40
}
```

```jadpo check project=e-tools-signature-invalid-fixed file=domains/memos/types/memo.jadpo hidden
/// A memo's text.
type Memo = Text {
    max_length: 200
}
```

```jadpo check project=e-tools-signature-invalid-fixed file=domains/memos/types/new_memo.jadpo hidden
use memos/types { Memo }

/// A memo to keep.
type NewMemo = Input {
    text: Memo
}
```

```jadpo check project=e-tools-signature-invalid-fixed file=domains/memos/types/memo_view.jadpo hidden
use memos/types { Memo }

/// A memo as it was kept.
type MemoView = Output {
    text: Memo
}
```

```jadpo check project=e-tools-signature-invalid-fixed file=domains/memos/actions/shout.jadpo hidden
use memos/types { MemoView, NewMemo }

/// Says a memo back.
action shout(input: NewMemo) -> MemoView {
    return MemoView {
        text: input.text
    }
}
```

```jadpo check project=e-tools-signature-invalid-fixed file=domains/memos/entities/member.jadpo hidden migrate=initial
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

```jadpo check project=e-tools-signature-invalid-fixed file=domains/memos/tools/memo_tools.jadpo
use memos/actions { shout }

/// Memos an agent keeps for the member who signed it in.
tools MemoTools {
    actions: [shout]
}
```

The tool's answer is `{ "text": ... }`, with a schema an agent can read.

## Related

- [Actions as tools for agents](../language/07-http.md#actions-as-tools-for-agents)
