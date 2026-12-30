# `email.sent_in_bulk`

A transactional email is sent to each item of a loop or a batch with the same words for everyone, as bulk mail is, without bulk mail's unsubscribe.

## Why Jadpo refuses it

An `EmailMessage` is transactional: it tells one person about their own
account, order or request, and goes to them whether or not they want
newsletters. The same news sent to many people is bulk mail, which carries
a one-click unsubscribe and isn't sent to anyone who used it. Sending it as
an `EmailMessage` would skip both, and mail providers send a sender's mail
to spam when its readers can't stop what they didn't ask for.

Jadpo can't read what an email means, so it looks at how it is sent. It
reports an email when both of these hold:

- It is emitted for each item of a `for` loop, or by the action a
  batch's `each:` calls.
- Only its `to:` and `locale:` differ from one item to the next.

An email that names each person's own book or total is never reported. A
notice can rightly tell everyone the same thing, such as a service
outage, so you can keep the code and say why.

## What it looks like

`send_news` sends the same `NewsIssue` to every member, and `NewsIssue` is
an `EmailMessage`.

```jadpo check project=e-email-sent-in-bulk file=app.jadpo hidden
application {
    display_name: "Notes"
    connections: {
        mail: {
            driver: Driver.smtp
            host: "smtp.notes.example"
        }
    }
    email: {
        connection: mail
        from: "hello@notes.example"
    }
    events: {
        store: main
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-email-sent-in-bulk file=domains/notes/entities/member.jadpo hidden
entity Member {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=e-email-sent-in-bulk file=domains/notes/queries/every_member.jadpo hidden
use notes/entities { Member }

/// Every member.
query every_member() -> List<Member> {
    from: Member
    order: [Member.email asc]
    limit: every
}
```

```jadpo check project=e-email-sent-in-bulk file=domains/notes/types/headline.jadpo hidden
type Headline = Text {
    min_length: 1
    max_length: 120
}
```

```jadpo check project=e-email-sent-in-bulk file=domains/notes/translations/en_gb.jadpo hidden
translations {
    news_issue: "News from Notes"
}
```

```jadpo check project=e-email-sent-in-bulk file=domains/notes/emails/news_issue.html hidden
<h1>{{ headline }}</h1>
```

```jadpo check project=e-email-sent-in-bulk file=domains/notes/emails/news_issue.txt hidden
{{ headline }}
```

```jadpo check project=e-email-sent-in-bulk file=domains/notes/emails/news_issue.jadpo hidden migrate=initial
use notes/types { Headline }

/// This month's news, sent to every member.
type NewsIssue = EmailMessage {
    headline: Headline
}
```

`domains/notes/actions/send_news.jadpo`:

```jadpo check project=e-email-sent-in-bulk file=domains/notes/actions/send_news.jadpo expect=email.sent_in_bulk
use notes/types { Headline }
use notes/queries { every_member }
use notes/emails { NewsIssue }

/// Sends this month's news to every member.
action send_news(headline: Headline) -> Unit {
    for member in every_member() {
        emit NewsIssue {
            to: member.email
            locale: Locale.en_gb
            headline: headline
        }
    }
}
```

```text output
error: `NewsIssue` is sent as bulk mail is
 --> domains/notes/actions/send_news.jadpo:8:9
  |
8 |         emit NewsIssue {
  |         ^^^^^^^^^^^^^^^^ emitted for each item, the same words to each
  reason: `NewsIssue` is a transactional email, which tells one person about their own account, and it is emitted for each item of a loop with nothing in it but the address differing from one item to the next: that is bulk mail, which carries a one-click unsubscribe and isn't sent to an address that used it.
  next: Declare `type NewsIssue = BulkEmailMessage { ... }` if it is the same news for everyone, or write `decline email.sent_in_bulk: "<why>"` above it if this is deliberate (agent)
  rule: email.sent_in_bulk
  help: https://jadpo.dev/docs/errors/email.sent_in_bulk

check failed: 1 error, 7 files
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If it is news for everyone**, declare it as bulk mail. In
`domains/notes/emails/news_issue.jadpo`:

```jadpo check project=e-email-sent-in-bulk-fix file=domains/notes/emails/news_issue.jadpo
use notes/types { Headline }

/// This month's news, sent to every member.
type NewsIssue = BulkEmailMessage {
    headline: Headline
}
```

```jadpo check project=e-email-sent-in-bulk-fix file=app.jadpo hidden
use notes/entities { Member }

application {
    display_name: "Notes"
    connections: {
        mail: {
            driver: Driver.smtp
            host: "smtp.notes.example"
        }
        news: {
            driver: Driver.smtp
            host: "news.notes.example"
        }
    }
    email: {
        connection: mail
        from: "hello@notes.example"
        bulk: {
            connection: news
            signing_key: config.unsubscribe_key
        }
    }
    events: {
        store: main
    }
}

principal {
    user: {
        subject: Member.email
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-email-sent-in-bulk-fix file=config.jadpo hidden
config {
    site: Url {
        default: "https://notes.example"
    }
    unsubscribe_key: SigningKey
}
```

```jadpo check project=e-email-sent-in-bulk-fix file=authentication.jadpo hidden
authentication {
    browser_session: {
        cookie: "notes_session"
        origin: config.site
    }
}
```

```jadpo check project=e-email-sent-in-bulk-fix file=api/main.jadpo_record hidden
// Generated by Jadpo from the routes of API main; update it with `jadpo api update`, never by hand.
record api 1

api main
    authentication browser_session

POST /email/unsubscribe
    generated unsubscribe
    authentication none
    input EmailUnsubscribe (body)
    status 204
```

```jadpo check project=e-email-sent-in-bulk-fix file=domains/notes/entities/member.jadpo hidden
entity Member {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=e-email-sent-in-bulk-fix file=domains/notes/queries/every_member.jadpo hidden
use notes/entities { Member }

/// Every member.
query every_member() -> List<Member> {
    from: Member
    order: [Member.email asc]
    limit: every
}
```

```jadpo check project=e-email-sent-in-bulk-fix file=domains/notes/types/headline.jadpo hidden
type Headline = Text {
    min_length: 1
    max_length: 120
}
```

```jadpo check project=e-email-sent-in-bulk-fix file=domains/notes/translations/en_gb.jadpo hidden
translations {
    news_issue: "News from Notes"
}
```

```jadpo check project=e-email-sent-in-bulk-fix file=domains/notes/emails/news_issue.html hidden
<h1>{{ headline }}</h1>
<p><a href="{{ unsubscribe_link }}">Unsubscribe</a></p>
```

```jadpo check project=e-email-sent-in-bulk-fix file=domains/notes/emails/news_issue.txt hidden
{{ headline }}

Unsubscribe: {{ unsubscribe_link }}
```

```jadpo check project=e-email-sent-in-bulk-fix file=domains/notes/actions/send_news.jadpo hidden migrate=initial
use notes/types { Headline }
use notes/queries { every_member }
use notes/emails { NewsIssue }

/// Sends this month's news to every member.
action send_news(headline: Headline) -> Unit {
    for member in every_member() {
        emit NewsIssue {
            to: member.email
            locale: Locale.en_gb
            headline: headline
        }
    }
}
```

It now goes through `email: { bulk: }`'s connection, with a one-click
unsubscribe, and not to anyone who used it. Its templates write
`{{ unsubscribe_link }}`, and members who didn't ask for the news are left
out by the query that picks the readers.

**If each person needs it, whatever they chose**, keep it and say why,
with a `decline` line above the action. In
`domains/notes/actions/send_news.jadpo`:

```jadpo check project=e-email-sent-in-bulk-decline file=domains/notes/actions/send_news.jadpo
use notes/types { Headline }
use notes/queries { every_member }
use notes/emails { NewsIssue }

/// Sends this month's news to every member.
decline email.sent_in_bulk: "The monthly report is part of the service each member's contract includes."
action send_news(headline: Headline) -> Unit {
    for member in every_member() {
        emit NewsIssue {
            to: member.email
            locale: Locale.en_gb
            headline: headline
        }
    }
}
```

```jadpo check project=e-email-sent-in-bulk-decline file=app.jadpo hidden
application {
    display_name: "Notes"
    connections: {
        mail: {
            driver: Driver.smtp
            host: "smtp.notes.example"
        }
    }
    email: {
        connection: mail
        from: "hello@notes.example"
    }
    events: {
        store: main
    }
}

locales {
    default: Locale.en_gb
    supported: [Locale.en_gb]
}
```

```jadpo check project=e-email-sent-in-bulk-decline file=domains/notes/entities/member.jadpo hidden
entity Member {
    id: Uuid
    email: Email {
        unique: true
    }

    policy: {
        create: [Access.public]
        read: [Access.public, Access.system]
    }
}
```

```jadpo check project=e-email-sent-in-bulk-decline file=domains/notes/queries/every_member.jadpo hidden
use notes/entities { Member }

/// Every member.
query every_member() -> List<Member> {
    from: Member
    order: [Member.email asc]
    limit: every
}
```

```jadpo check project=e-email-sent-in-bulk-decline file=domains/notes/types/headline.jadpo hidden
type Headline = Text {
    min_length: 1
    max_length: 120
}
```

```jadpo check project=e-email-sent-in-bulk-decline file=domains/notes/translations/en_gb.jadpo hidden
translations {
    news_issue: "News from Notes"
}
```

```jadpo check project=e-email-sent-in-bulk-decline file=domains/notes/emails/news_issue.html hidden
<h1>{{ headline }}</h1>
```

```jadpo check project=e-email-sent-in-bulk-decline file=domains/notes/emails/news_issue.txt hidden
{{ headline }}
```

```jadpo check project=e-email-sent-in-bulk-decline file=domains/notes/emails/news_issue.jadpo hidden migrate=initial
use notes/types { Headline }

/// This month's news, sent to every member.
type NewsIssue = EmailMessage {
    headline: Headline
}
```

The reason is kept with the action for a reviewer to read, and the check
passes.

## Related

- [Bulk mail](../language/16-built-in-services.md#bulk-mail)
- [Keeping code as it is, with a reason](../language/01-project-layout-and-modules.md#keeping-code-as-it-is-with-a-reason)
