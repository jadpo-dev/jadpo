# Jadpo for Claude Code

This folder is the Jadpo agent skill, and a Claude Code plugin that holds
it. The skill teaches Claude to write and change apps in
[Jadpo](https://jadpo.dev), a programming language for web backends written
mainly by coding agents and reviewed by people. No model has seen Jadpo
before, so the skill sends Claude to the docs and the compiler instead of
its memory of other languages.

## Install

```sh
claude plugin marketplace add jadpo-dev/jadpo
claude plugin install jadpo@jadpo
```

Claude loads the skill when a project holds an `app.jadpo` file, when you
ask for Jadpo code, or when `jadpo check` reports an error. You can also run
it as `/jadpo:jadpo`.

## What it does

The plugin is one file of instructions, [SKILL.md](SKILL.md). It runs no
code of its own and sends nothing anywhere. It tells Claude to:

- read Jadpo's docs from `https://jadpo.dev`: the primer, `llms.txt` and
  the topics a task needs;
- run the `jadpo` compiler you have installed: `jadpo explain`,
  `jadpo check --json`, `jadpo test --json` and the other commands the
  skill names;
- stop and ask you before a decision the app's owner makes;
- report a bug in Jadpo only through you, never on its own.

The skill's links go to the docs of the latest release. Install `jadpo`
itself from [jadpo.dev](https://jadpo.dev).

## Licence

Apache-2.0, as the rest of the
[repository](https://github.com/jadpo-dev/jadpo).
