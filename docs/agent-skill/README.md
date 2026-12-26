# Jadpo for Claude Code and Codex

This folder is the Jadpo agent skill, and a plugin for Claude Code and for
Codex that holds it. The skill teaches a coding agent to write and change
apps in [Jadpo](https://jadpo.dev), a programming language for web
backends written mainly by coding agents and reviewed by people. No model
has seen Jadpo before, so the skill sends the agent to the docs and the
compiler instead of its memory of other languages.

## Install

In Claude Code:

```sh
claude plugin marketplace add jadpo-dev/jadpo
claude plugin install jadpo@jadpo
```

In Codex:

```sh
codex plugin marketplace add jadpo-dev/jadpo
codex plugin add jadpo@jadpo
```

Once the marketplace is added, the ChatGPT desktop app can install it
from its Plugins directory too.

The agent loads the skill when a project holds an `app.jadpo` file, when
you ask for Jadpo code, or when `jadpo check` reports an error. In Claude
Code you can also run it as `/jadpo:jadpo`.

## What it does

The plugin is one file of instructions,
[skills/jadpo/SKILL.md](https://github.com/jadpo-dev/jadpo/blob/main/docs/agent-skill/skills/jadpo/SKILL.md), and the same file serves
both tools. It runs no code of its own and sends nothing anywhere. It
tells the agent to:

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
