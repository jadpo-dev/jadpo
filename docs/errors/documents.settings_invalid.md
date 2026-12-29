# `documents.settings_invalid`

An application's `documents:` holds something it doesn't take, a `layout:` that isn't a document layout, or a `connection:` whose package doesn't provide `documents`.

## Why Jadpo refuses it

`documents:` names the layout every document is wrapped in, a `.html`
file in `shared/documents/`. If the layout isn't there, every document
would go out unwrapped, with nothing to say so. The same would happen
with a setting `documents:` doesn't take, such as a misspelt `layout:`.
So Jadpo refuses both where they are written.

`connection:` names the connection that turns each document's HTML into
a PDF. Its package has to map the `documents` capability in
`provides/documents.jadpo`. Without that mapping, or with a name that
isn't a package's connection, no PDF could be made. Nor could one be
made by a `documents.pdf` call in an app whose `documents:` names no
connection. Each of these is refused too.

## What it looks like

`app.jadpo` names a layout nobody has written yet:

```jadpo check project=e-documents-settings-invalid file=app.jadpo expect=documents.settings_invalid
application {
    display_name: "Acme"
    documents: {
        layout: "shared/documents/letterhead.html"
    }
}
```

```text output
error: `layout:` names `shared/documents/letterhead.html`, which doesn't exist
 --> app.jadpo:4:17
  |
4 |         layout: "shared/documents/letterhead.html"
  |                 ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ no such file
  reason: `layout:` names the file every document is wrapped in, so it must exist.
  next: Create `shared/documents/letterhead.html`, reading `{{ content }}` where each document goes, or name a layout that is there (agent)
  rule: documents.settings_invalid
  help: https://jadpo.dev/docs/errors/documents.settings_invalid

check failed: 1 error, 1 file
```

`(agent)` at the end of the `next:` line means your coding agent can make
the fix itself.

## How to fix it

**If the layout is new**, write it, reading `{{ content }}` where each
document goes. In `shared/documents/letterhead.html`:

```jadpo check project=e-documents-settings-invalid-fix file=shared/documents/letterhead.html
<!doctype html>
<html dir="{{ locale.direction }}">
<body>
<header>Acme</header>
{{ content }}
</body>
</html>
```

```jadpo check project=e-documents-settings-invalid-fix file=app.jadpo hidden
application {
    display_name: "Acme"
    documents: {
        layout: "shared/documents/letterhead.html"
    }
}
```

Every document is now wrapped in the letterhead.

**If the app has one layout already**, keep it in
`shared/documents/layout.html` and leave `documents:` out, since that
file is the layout when nothing else is named:

```jadpo check project=e-documents-settings-invalid-fix-2 file=app.jadpo
application {
    display_name: "Acme"
}
```

```jadpo check project=e-documents-settings-invalid-fix-2 file=shared/documents/layout.html hidden
<!doctype html>
<html dir="{{ locale.direction }}">
<body>{{ content }}</body>
</html>
```

Every document is wrapped in `shared/documents/layout.html`.

## Related

- [Documents](../language/16-built-in-services.md#documents)
- [What `application { }` holds](../language/01-project-layout-and-modules.md#what-application---holds)
