# `pages.production_refused`

The app's pages were to be checked with a database that isn't on this machine, which may be production.

## Why Jadpo refuses it

`jadpo pages check` draws every page it finds, with whatever your database holds. It is for trying your pages on your machine, so it reaches only a database on this machine, through a Unix socket, `localhost`, `127.0.0.1` or `::1`. A database anywhere else may hold real people's data, so the command refuses it before it opens anything. No flag skips this.

Jadpo won't decide that a database elsewhere is safe to read. Only you know whose data is in it.

## What it looks like

A project that keeps notes:

```jadpo check project=e-pages-production file=app.jadpo hidden
application {}
```

```jadpo check project=e-pages-production file=domains/notes/types/note_body.jadpo hidden
/// What a note says.
type NoteBody = Text {
    max_length: 500
}
```

```jadpo check project=e-pages-production file=domains/notes/entities/note.jadpo hidden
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

```jadpo check project=e-pages-production file=domains/notes/actions/add_note.jadpo migrate=initial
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


`--url` names a database on another server:

```sh run project=e-pages-production expect=pages.production_refused
jadpo pages check --url postgresql://app@db.example.com/notes
```

```text output
error: The database `main` at db.example.com isn't on this machine
  reason: `jadpo pages check` opens the app's pages on your machine only, so it reaches only a database on this machine: a Unix socket, `localhost`, `127.0.0.1` or `::1`. One anywhere else may be production. Nothing was run.
  next: Give the connection's setting a database on this machine with `jadpo config set`, or start `jadpo dev`, which starts one (human)
  rule: pages.production_refused
  help: https://jadpo.dev/docs/errors/pages.production_refused
```

`(human)` at the end of the `next:` line tells your coding agent to stop and ask you which fix you want, because the choice is yours to make: it decides which database the pages are drawn from.

## How to fix it

**If the pages are to be drawn from the database `jadpo dev` starts**, leave out `--url` and run it while `jadpo dev` is running in another terminal:

```sh
jadpo pages check
```

The pages hold what the app does under `jadpo dev`.

**If you keep a development database of your own**, name it:

```sh
jadpo pages check --url postgresql://localhost/notes_dev
```

Either way the pages are drawn from a database on this machine.

## Related

- [Checking your own pages](../language/22-pages.md#checking-your-own-pages)
- [`jadpo pages check`](../language/14-tooling.md#jadpo-pages-check)
