# `cli.new_arguments`

A `jadpo new` command names no project, more than one, or a `--ci` host it doesn't write for.

## Why Jadpo refuses it

`jadpo new` makes a folder of the name it is given, holding the project. It makes one, so it needs one name. `--ci` names the CI service whose file it writes beside the project: `github`, the default, `gitlab`, or `none`.

## What it looks like

No name is given:

```sh run project=e-new-arguments expect=cli.new_arguments
jadpo new
```

```text output
error: `jadpo new` needs a name for the project
  reason: It makes a folder of that name holding the project.
  next: Run `jadpo new <name>`, for example `jadpo new my-app` (agent)
  rule: cli.new_arguments
  help: https://jadpo.dev/docs/errors/cli.new_arguments
```

`(agent)` at the end of the `next:` line means your coding agent can make the fix itself.

`--ci` names a CI service Jadpo writes no file for:

```sh run project=e-new-arguments expect=cli.new_arguments
jadpo new todo --ci bitbucket
```

```text output
error: `--ci` takes `github`, `gitlab` or `none`, not `bitbucket`
  reason: It names the CI service whose file the project gets. For another service, use `--ci none` and run `jadpo ci` in its job.
  next: Use `--ci github`, `--ci gitlab` or `--ci none` (agent)
  rule: cli.new_arguments
  help: https://jadpo.dev/docs/errors/cli.new_arguments
```

## How to fix it

**If you want a new project**, name its folder:

```sh
jadpo new todo
```

It writes the project in `todo/`, passing `jadpo check` and `jadpo test` as written.

**If your project is on another CI service**, start it with no CI file,
and run `jadpo ci` in that service's job:

```sh
jadpo new todo --ci none
```

The project has no CI file, and passes `jadpo ci` wherever that service runs it.

## Related

- [`jadpo new`](../language/14-tooling.md#jadpo-new)
- [The `jadpo` command](../language/14-tooling.md#the-jadpo-command)
