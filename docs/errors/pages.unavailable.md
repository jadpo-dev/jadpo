# `pages.unavailable`

The database the app's pages are checked with couldn't be reached or has migrations not yet applied, or the browser stopped.

## Why Jadpo refuses it

The pages are drawn from the database as the app draws them, so it has to answer and hold every migration the project has. `jadpo pages check` changes nothing, so it never applies a migration itself: it stops and says which is waiting.

An app that keeps records in D1 is refused under this rule too, because the command can draw pages only from PostgreSQL. So is a run whose browser stops.

## What it looks like

A project that keeps notes:

```jadpo check project=e-pages-unavailable file=app.jadpo hidden
application {}
```

```jadpo check project=e-pages-unavailable file=domains/notes/types/note_body.jadpo hidden
/// What a note says.
type NoteBody = Text {
    max_length: 500
}
```

```jadpo check project=e-pages-unavailable file=domains/notes/entities/note.jadpo hidden
use notes/types { NoteBody }

/// Something to remember.
entity Note {
    id: Uuid
    body: NoteBody

    policy: {
        create: [Access.public]
        read: [Access.public]
    }
}
```

```jadpo check project=e-pages-unavailable file=domains/notes/actions/add_note.jadpo migrate=initial
use notes/entities { Note }
use notes/types { NoteBody }

/// Writes a note down.
action add_note(body: NoteBody) -> Note {
    return Note.create {
        set: {
            body: body
        }
    }
}
```


`--url` names a database on this machine whose server isn't running:

```sh run project=e-pages-unavailable expect=pages.unavailable
jadpo pages check --url postgresql://localhost:5499/notes
```

```text output
error: The database `main` can't be reached
  reason: Connecting to it failed, so nothing was run.
  next: Check the database is running, then run `jadpo pages check` again (human)
  rule: pages.unavailable
  help: https://jadpo.dev/docs/errors/pages.unavailable
```

`(human)` at the end of the `next:` line tells your coding agent to stop and ask you which fix you want, because the choice is yours to make: it decides which database the pages are drawn from, and whether its migrations are applied.

## How to fix it

**If the server isn't running**, start it, or run the command while `jadpo dev` is running and leave out `--url`:

```sh
jadpo pages check
```

The pages are drawn from the database `jadpo dev` started, which has every migration applied.

**If migrations are waiting**, apply them, then check again:

```sh
jadpo migrate apply --url postgresql://localhost/notes_dev
jadpo pages check --url postgresql://localhost/notes_dev
```

The pages are drawn from the same database, now up to date.

**If the browser stopped**, run the command again, or name another:

```sh
CHROME=/usr/local/bin/chromium jadpo pages check
```

The pages are opened in the one you named.

**If the app keeps records in D1**, try its pages by hand:

```sh
jadpo dev
```

Each page is at the address it prints, for you to open yourself.

## Related

- [Checking your own pages](../language/22-pages.md#checking-your-own-pages)
- [`jadpo pages check`](../language/14-tooling.md#jadpo-pages-check)
